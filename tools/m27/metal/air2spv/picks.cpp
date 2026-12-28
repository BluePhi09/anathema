// SPDX-License-Identifier: MIT
// picks.cpp: textures and samplers chosen at run time, for devices without descriptor indexing (Options::fixedBindings).
// There every texture a function uses is a descriptor of its own, so an operation on ts[i], or on a ? t : u, has none it
// could name. Such an operation becomes one copy per texture (and sampler) it may mean, behind a switch on which it is.
//  - An index past the end of its array picks nothing: a read gives 0, a write goes nowhere.
//  - A sample that takes its level from its neighbours (implicit derivatives) would lose them inside a branch: there all
//    copies run and the right result is taken.
// What this cannot follow stays as it is, and textureCall refuses it by name.
#include "internal.h"

#include <llvm/IR/Constants.h>
#include <llvm/IR/IRBuilder.h>
#include <llvm/IR/InstIterator.h>
#include <llvm/IR/Instructions.h>
#include <llvm/IR/Module.h>
#include <llvm/Analysis/Utils/Local.h>
#include <llvm/Analysis/ValueTracking.h>
#include <llvm/Transforms/Utils/BasicBlockUtils.h>
#include <llvm/Transforms/Utils/Local.h>
#include <set>

using namespace llvm;

namespace air2spv {

namespace {

constexpr size_t kMaxCopies = 128; // no pipeline can have more descriptors than that on such a device

struct Picks {
	Module &M;
	Function &F;
	const std::vector<ArgRole> &roles;
	const DataLayout &DL;
	Type *i32;

	struct Leaf {
		Argument *a = nullptr;
		unsigned element = 0;
		GlobalVariable *g = nullptr; // a constexpr sampler
	};
	std::vector<Leaf> leaves{Leaf()}; // a handle's number is its place here; 0: none
	std::map<const Value *, unsigned> firstOf;
	std::map<const Value *, Value *> numbers;
	std::map<const Value *, std::vector<const Value *>> from; // choices -> what they choose from
	std::map<const Value *, std::pair<unsigned, unsigned>> range; // the leaves a value may be: first, count

	Picks(Module &m, Function &f, const std::vector<ArgRole> &r) : M(m), F(f), roles(r), DL(m.getDataLayout()), i32(Type::getInt32Ty(m.getContext())) {}

	// the elements of a handle argument, 0 if it is none
	unsigned elements(const Argument *a) const
	{
		const std::string &r = roles[a->getArgNo()].role;
		if (r != "air.texture" && r != "air.sampler")
			return 0;
		Type *t = a->hasByValAttr() ? a->getParamByValType() : a->getType();
		uint64_t n = DL.getTypeAllocSize(t) / 8;
		return n <= kMaxCopies ? (unsigned)n : 0;
	}

	unsigned first(Argument *a)
	{
		auto [it, fresh] = firstOf.try_emplace(a, (unsigned)leaves.size());
		if (fresh)
			for (unsigned i = 0; i < elements(a); i++)
				leaves.push_back({a, i, nullptr});
		return it->second;
	}

	Value *known(const Value *v, unsigned n, unsigned count = 1)
	{
		range[v] = {n, count};
		return numbers[v] = ConstantInt::get(i32, n);
	}

	// the number of handle v, computed where v is; nullptr: not to be followed
	Value *number(Value *v)
	{
		if (auto it = numbers.find(v); it != numbers.end())
			return it->second;
		Value *s = v->stripPointerCasts();
		if (auto *ev = dyn_cast<ExtractValueInst>(s)) {
			if (Value *in = FindInsertedValue(ev->getAggregateOperand(), ev->getIndices()); in && in != s)
				s = in->stripPointerCasts();
		}
		if (s != v) {
			from[v] = {s};
			Value *n = number(s);
			return numbers[v] = n;
		}
		if (isa<ConstantPointerNull>(v) || isa<UndefValue>(v))
			return known(v, 0);
		if (auto *g = dyn_cast<GlobalVariable>(v)) {
			auto [it, fresh] = firstOf.try_emplace(g, (unsigned)leaves.size());
			if (fresh)
				leaves.push_back({nullptr, 0, g});
			return known(v, it->second);
		}
		if (auto *a = dyn_cast<Argument>(v))
			return numbers[v] = !a->hasByValAttr() && a->getType()->isPointerTy() && elements(a) == 1 ? known(v, first(a)) : nullptr;
		if (auto *c = dyn_cast<CallInst>(v)) {
			Function *f = c->getCalledFunction();
			return numbers[v] = f && (f->getName() == "air.get_read_sampler" || f->getName().starts_with("air.get_null_")) ? known(v, 0) : nullptr;
		}
		if (auto *ev = dyn_cast<ExtractValueInst>(v)) {
			auto *a = dyn_cast<Argument>(ev->getAggregateOperand());
			return numbers[v] = a && ev->getNumIndices() == 1 && ev->getIndices()[0] < elements(a) ? known(v, first(a) + ev->getIndices()[0]) : nullptr;
		}
		if (auto *s = dyn_cast<SelectInst>(v)) {
			from[v] = {s->getTrueValue(), s->getFalseValue()};
			Value *t = number(s->getTrueValue()), *f = number(s->getFalseValue());
			return numbers[v] = t && f ? IRBuilder<>(s).CreateSelect(s->getCondition(), t, f, "ana.pick") : nullptr;
		}
		if (auto *p = dyn_cast<PHINode>(v)) {
			PHINode *n = PHINode::Create(i32, p->getNumIncomingValues(), "ana.pick", p->getIterator());
			numbers[v] = n;
			bool ok = true;
			for (unsigned i = 0; i < p->getNumIncomingValues(); i++) {
				from[v].push_back(p->getIncomingValue(i));
				Value *x = number(p->getIncomingValue(i));
				ok &= x != nullptr;
				n->addIncoming(x ? x : ConstantInt::get(i32, 0), p->getIncomingBlock(i));
			}
			if (!ok)
				broken.insert(v);
			return n;
		}
		if (auto *l = dyn_cast<LoadInst>(v))
			return numbers[v] = element(l);
		return numbers[v] = nullptr;
	}
	std::set<const Value *> broken; // loops of choices with something in them that is not to be followed

	// ts[i]: a handle loaded from an array argument, passed byval
	Value *element(LoadInst *l)
	{
		IRBuilder<> B(l);
		Value *at = B.getInt64(0), *p = l->getPointerOperand()->stripPointerCasts();
		while (auto *g = dyn_cast<GetElementPtrInst>(p)) {
			at = B.CreateAdd(at, B.CreateSExtOrTrunc(emitGEPOffset(&B, DL, g), B.getInt64Ty()));
			p = g->getPointerOperand()->stripPointerCasts();
		}
		auto *a = dyn_cast<Argument>(p);
		if (!a || !a->hasByValAttr() || !elements(a))
			return nullptr;
		unsigned n = elements(a), f = first(a);
		if (auto *c = dyn_cast<ConstantInt>(at))
			return c->getZExtValue() % 8 == 0 && c->getZExtValue() / 8 < n ? known(l, f + (unsigned)(c->getZExtValue() / 8)) : known(l, 0);
		range[l] = {f, n};
		Value *i = B.CreateLShr(at, 3);
		return B.CreateSelect(B.CreateICmpULT(i, B.getInt64(n)), B.CreateAdd(B.CreateTrunc(i, i32), B.getInt32(f)), B.getInt32(0), "ana.pick");
	}

	// every leaf v may be; false: one of its choices is not to be followed
	bool reach(const Value *v, std::set<const Value *> &seen, std::set<unsigned> &out)
	{
		if (!seen.insert(v).second)
			return true;
		if (broken.count(v))
			return false;
		if (auto it = range.find(v); it != range.end())
			for (unsigned i = 0; i < it->second.second; i++)
				out.insert(it->second.first + i);
		if (auto it = from.find(v); it != from.end())
			for (const Value *x : it->second)
				if (!reach(x, seen, out))
					return false;
		return true;
	}

	Value *handle(IRBuilder<> &B, unsigned leaf, Type *t)
	{
		const Leaf &l = leaves[leaf];
		if (l.g)
			return l.g;
		if (!l.a)
			return Constant::getNullValue(t);
		if (l.a->hasByValAttr())
			return B.CreateLoad(t, B.CreateConstGEP1_64(B.getInt8Ty(), l.a, l.element * 8));
		return l.a->getType()->isPointerTy() ? (Value *)l.a : B.CreateExtractValue(l.a, {l.element});
	}

	static bool straight(const Value *n) { return isa<ConstantInt>(n); }

	bool lower(CallInst *ci, bool fragment)
	{
		StringRef name = ci->getCalledFunction()->getName();
		StringRef op = name.drop_front(4).split('.').first;
		Value *tex = ci->getArgOperand(0), *smp = nullptr;
		if (ci->arg_size() > 1 && ci->getArgOperand(1)->getType()->isPointerTy() && ci->getArgOperand(1)->getType()->getPointerAddressSpace() == 2)
			smp = ci->getArgOperand(1);
		Value *tn = number(tex), *sn = smp ? number(smp) : nullptr;
		if (!tn || (smp && !sn) || (straight(tn) && (!smp || straight(sn))))
			return false;
		std::set<unsigned> ts, ss;
		std::set<const Value *> seen;
		if (!reach(tex, seen, ts) || (smp && !reach(smp, seen, ss)))
			return false;
		ts.erase(0);
		if (!smp)
			ss = {0};
		if (ts.size() * ss.size() > kMaxCopies)
			throw Unsupported("a choice among " + std::to_string(ts.size() * ss.size()) + " textures and samplers, on a device without descriptor indexing");

		const bool sample = op.starts_with("sample_"), grad = op.contains("_grad"), lodQuery = op.starts_with("calculate_");
		bool neighbours = fragment && !grad && (sample || lodQuery);
		if (neighbours && sample) // ..., i1 offset?, offset, i1 level?, lod, min_lod, access: a constant "level" needs none
			for (unsigned i = ci->arg_size() - 1, flags = 0; i > 1 && flags < 1; i--)
				if (ci->getArgOperand(i)->getType()->isIntegerTy(1)) {
					flags++;
					if (auto *c = dyn_cast<ConstantInt>(ci->getArgOperand(i)); c && c->isOne())
						neighbours = false;
				}

		// the members of the result one by one: {texel, residency}, a vector, a number or nothing
		Type *rt = ci->getType();
		std::vector<Type *> parts;
		if (auto *st = dyn_cast<StructType>(rt)) parts.assign(st->element_begin(), st->element_end());
		else if (!rt->isVoidTy()) parts.push_back(rt);
		auto part = [&](IRBuilder<> &B, Value *v, unsigned i) { return rt->isStructTy() ? B.CreateExtractValue(v, {i}) : v; };
		std::vector<Value *> result;
		for (Type *t : parts)
			result.push_back(op.starts_with("is_null_") ? ConstantInt::get(t, 1) : Constant::getNullValue(t));
		auto copy = [&](IRBuilder<> &B, unsigned t, unsigned s) {
			auto *c = cast<CallInst>(ci->clone());
			c->setArgOperand(0, handle(B, t, tex->getType()));
			if (smp && !isa<CallInst>(smp->stripPointerCasts())) // get_read_sampler stays
				c->setArgOperand(1, handle(B, s, smp->getType()));
			return B.Insert(c);
		};
		IRBuilder<> B(ci);
		const unsigned step = (unsigned)leaves.size();
		Value *which = smp ? B.CreateAdd(tn, B.CreateMul(sn, B.getInt32(step))) : tn;
		if (neighbours) {
			for (unsigned s : ss)
				for (unsigned t : ts) {
					Value *c = copy(B, t, s), *is = B.CreateICmpEQ(which, B.getInt32(t + s * step));
					for (unsigned i = 0; i < parts.size(); i++)
						result[i] = B.CreateSelect(is, part(B, c, i), result[i]);
				}
		} else {
			BasicBlock *head = ci->getParent(), *join = SplitBlock(head, ci->getIterator());
			join->setName("ana.picked");
			head->getTerminator()->eraseFromParent();
			B.SetInsertPoint(head);
			SwitchInst *sw = B.CreateSwitch(which, join, (unsigned)(ts.size() * ss.size()));
			std::vector<PHINode *> phis;
			for (unsigned i = 0; i < parts.size(); i++) {
				phis.push_back(PHINode::Create(parts[i], (unsigned)(ts.size() * ss.size()) + 1, "", ci->getIterator()));
				phis[i]->addIncoming(result[i], head);
				result[i] = phis[i];
			}
			for (unsigned s : ss)
				for (unsigned t : ts) {
					BasicBlock *bb = BasicBlock::Create(M.getContext(), "ana.pick", &F, join);
					sw->addCase(B.getInt32(t + s * step), bb);
					IRBuilder<> C(bb);
					Value *c = copy(C, t, s);
					for (unsigned i = 0; i < parts.size(); i++)
						phis[i]->addIncoming(part(C, c, i), bb);
					C.CreateBr(join);
				}
		}
		B.SetInsertPoint(ci);
		for (User *u : make_early_inc_range(ci->users()))
			if (auto *ev = dyn_cast<ExtractValueInst>(u); ev && ev->getNumIndices() == 1) {
				ev->replaceAllUsesWith(result[ev->getIndices()[0]]);
				ev->eraseFromParent();
			}
		if (!ci->use_empty()) {
			Value *all = parts.size() == 1 && !rt->isStructTy() ? result[0] : PoisonValue::get(rt);
			if (rt->isStructTy())
				for (unsigned i = 0; i < parts.size(); i++)
					all = B.CreateInsertValue(all, result[i], {i});
			ci->replaceAllUsesWith(all);
		}
		ci->eraseFromParent();
		return true;
	}
};

} // namespace

unsigned lowerPicks(Module &M, Function &F, const std::vector<ArgRole> &roles, bool fragment)
{
	std::vector<CallInst *> calls;
	std::set<const Instruction *> before;
	for (Instruction &in : instructions(F)) {
		before.insert(&in);
		if (auto *c = dyn_cast<CallInst>(&in))
			if (Function *f = c->getCalledFunction(); f && f->getName().starts_with("air.") && c->arg_size() && c->getArgOperand(0)->getType()->isPointerTy() &&
			    (f->getName().contains("_texture_") || f->getName().contains("_depth_")) && !f->getName().starts_with("air.get_null_"))
				calls.push_back(c);
	}
	Picks p(M, F, roles);
	unsigned n = 0;
	for (CallInst *c : calls)
		n += p.lower(c, fragment);
	// the numbers made for operations that needed none, and the handles nobody reads any more. A function without choices
	// stays as it came
	bool again = true;
	while (again) {
		again = false;
		for (Instruction &in : make_early_inc_range(instructions(F)))
			if ((n || !before.count(&in)) && isInstructionTriviallyDead(&in)) {
				in.eraseFromParent();
				again = true;
			}
	}
	return n;
}

} // namespace air2spv
