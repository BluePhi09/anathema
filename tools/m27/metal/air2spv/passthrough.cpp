// SPDX-License-Identifier: MIT
// passthrough.cpp: barycentric coordinates on devices without VK_KHR_fragment_shader_barycentric (AMD's before RDNA 2, Mesa's
// software driver). The fragment function reads them as one more varying (graphics.cpp, kBaryName), and a geometry shader made
// here writes it: it hands on what the vertex function put out and gives the corners the weights 100, 010 and 001.
#include "air2spv.h"

#include <spirv/unified1/spirv.hpp11>
#include <cstring>
#include <map>

namespace air2spv {

namespace {
struct Module {
	std::map<uint32_t, std::vector<uint32_t>> def;                  // types and constants: id -> the whole instruction
	std::map<uint32_t, std::vector<std::vector<uint32_t>>> deco;    // id -> {decoration, operands...}
	std::map<uint32_t, std::string> names;
	std::vector<uint32_t> caps;
	std::vector<std::pair<uint32_t, uint32_t>> in, out;             // variable, its type
	bool ok = false;

	explicit Module(const std::vector<uint32_t> &w)
	{
		std::vector<std::vector<uint32_t>> vars;
		for (size_t i = 5; i < w.size();) {
			const uint32_t n = w[i] >> 16, op = w[i] & 0xffff;
			if (!n || i + n > w.size()) return;
			std::vector<uint32_t> x(w.begin() + i, w.begin() + i + n);
			i += n;
			switch ((spv::Op)op) {
			case spv::Op::OpCapability: caps.push_back(x[1]); break;
			case spv::Op::OpName: names[x[1]] = std::string((const char *)&x[2], strnlen((const char *)&x[2], (n - 2) * 4)); break;
			case spv::Op::OpDecorate: deco[x[1]].push_back({x.begin() + 2, x.end()}); break;
			case spv::Op::OpTypeInt: case spv::Op::OpTypeFloat: case spv::Op::OpTypeVector: case spv::Op::OpTypeArray: case spv::Op::OpTypePointer: def[x[1]] = x; break;
			case spv::Op::OpConstant: def[x[2]] = x; break;
			case spv::Op::OpVariable: vars.push_back(x); break;
			case spv::Op::OpFunction: i = w.size(); break; // nothing of interest after this
			default: break;
			}
		}
		for (auto &v : vars) {
			auto p = def.find(v[1]);
			if (p == def.end()) continue;
			if (v[3] == (uint32_t)spv::StorageClass::Input) in.push_back({v[2], p->second[3]});
			if (v[3] == (uint32_t)spv::StorageClass::Output) out.push_back({v[2], p->second[3]});
		}
		ok = true;
	}
	int64_t decoration(uint32_t id, spv::Decoration d) const // its operand, -1: none
	{
		auto it = deco.find(id);
		if (it != deco.end())
			for (auto &x : it->second)
				if (x[0] == (uint32_t)d) return x.size() > 1 ? x[1] : 0;
		return -1;
	}
};

struct Writer {
	std::vector<uint32_t> caps, head, decos, types, code;
	uint32_t next = 1;
	static void put(std::vector<uint32_t> &v, spv::Op op, std::vector<uint32_t> a)
	{
		v.push_back((uint32_t)(a.size() + 1) << 16 | (uint32_t)op);
		v.insert(v.end(), a.begin(), a.end());
	}
	std::map<std::vector<uint32_t>, uint32_t> made;
	// a type (its id comes first) or a constant (its type, then its id): each only once
	uint32_t type(spv::Op op, std::vector<uint32_t> a)
	{
		std::vector<uint32_t> k = a;
		k.insert(k.begin(), (uint32_t)op);
		uint32_t &id = made[k];
		if (id) return id;
		id = next++;
		a.insert(a.begin() + (op == spv::Op::OpConstant || op == spv::Op::OpConstantComposite ? 1 : 0), id);
		put(types, op, a);
		return id;
	}
	uint32_t import(const Module &m, uint32_t t) // 0: a kind that can't be a varying
	{
		auto it = m.def.find(t);
		if (it == m.def.end()) return 0;
		const std::vector<uint32_t> &x = it->second;
		switch ((spv::Op)(x[0] & 0xffff)) {
		case spv::Op::OpTypeInt: return type(spv::Op::OpTypeInt, {x[2], x[3]});
		case spv::Op::OpTypeFloat: return type(spv::Op::OpTypeFloat, {x[2]});
		case spv::Op::OpTypeVector: { uint32_t e = import(m, x[2]); return e ? type(spv::Op::OpTypeVector, {e, x[3]}) : 0; }
		case spv::Op::OpTypeArray: { uint32_t e = import(m, x[2]), n = import(m, x[3]); return e && n ? type(spv::Op::OpTypeArray, {e, n}) : 0; }
		case spv::Op::OpConstant: { uint32_t e = import(m, x[1]); return e ? type(spv::Op::OpConstant, {e, x[3]}) : 0; }
		default: return 0;
		}
	}
	uint32_t variable(spv::StorageClass c, uint32_t t)
	{
		uint32_t p = type(spv::Op::OpTypePointer, {(uint32_t)c, t}), id = next++;
		put(types, spv::Op::OpVariable, {p, id, (uint32_t)c});
		return id;
	}
	void decorate(uint32_t id, spv::Decoration d, std::vector<uint32_t> a = {})
	{
		a.insert(a.begin(), {id, (uint32_t)d});
		put(decos, spv::Op::OpDecorate, a);
	}
};
}

bool readsBarycentricVarying(const std::vector<uint32_t> &fragment)
{
	Module f(fragment);
	for (auto &v : f.in)
		if (auto n = f.names.find(v.first); n != f.names.end() && n->second == kBaryName) return true;
	return false;
}

bool barycentricGeometry(const std::vector<uint32_t> &vertex, const std::vector<uint32_t> &fragment, unsigned corners, bool pointSize,
                         std::vector<uint32_t> &spirv, std::string &error)
{
	Module v(vertex), f(fragment);
	if (!v.ok || !f.ok || corners < 1 || corners > 3) { error = "barycentric coordinates: unreadable SPIR-V"; return false; }
	Writer w;
	w.caps = {(uint32_t)spv::Capability::Shader, (uint32_t)spv::Capability::Geometry};
	for (uint32_t c : v.caps)
		for (spv::Capability k : {spv::Capability::Float16, spv::Capability::Int16, spv::Capability::StorageInputOutput16, spv::Capability::ClipDistance})
			if (c == (uint32_t)k) w.caps.push_back(c);
	const uint32_t tVoid = w.type(spv::Op::OpTypeVoid, {}), tFn = w.type(spv::Op::OpTypeFunction, {tVoid});
	const uint32_t tU = w.type(spv::Op::OpTypeInt, {32, 0}), tI = w.type(spv::Op::OpTypeInt, {32, 1}), tF = w.type(spv::Op::OpTypeFloat, {32});
	const uint32_t tF3 = w.type(spv::Op::OpTypeVector, {tF, 3}), main = w.next++;
	auto num = [&](uint32_t x) { return w.type(spv::Op::OpConstant, {tU, x}); };
	const uint32_t zero = w.type(spv::Op::OpConstant, {tF, 0}), one = w.type(spv::Op::OpConstant, {tF, 0x3f800000});
	std::vector<uint32_t> iface;
	struct Copy { uint32_t in, out, type; };
	std::vector<Copy> copies;
	for (auto &o : v.out) {
		const int64_t bi = v.decoration(o.first, spv::Decoration::BuiltIn), loc = v.decoration(o.first, spv::Decoration::Location);
		if (bi == (int64_t)spv::BuiltIn::Layer || bi == (int64_t)spv::BuiltIn::ViewportIndex) { // a geometry shader can't read these
			error = "barycentric coordinates together with a layer or viewport from the vertex function, on this device";
			return false;
		}
		if (bi == (int64_t)spv::BuiltIn::PointSize) {
			if (corners != 1 || !pointSize) continue;
			w.caps.push_back((uint32_t)spv::Capability::GeometryPointSize);
		}
		const uint32_t t = w.import(v, o.second);
		if (!t || (bi < 0 && loc < 0)) { error = "barycentric coordinates: a vertex output of an unknown kind"; return false; }
		Copy c{w.variable(spv::StorageClass::Input, w.type(spv::Op::OpTypeArray, {t, num(corners)})), w.variable(spv::StorageClass::Output, t), t};
		for (uint32_t id : {c.in, c.out}) {
			if (bi >= 0) w.decorate(id, spv::Decoration::BuiltIn, {(uint32_t)bi});
			else w.decorate(id, spv::Decoration::Location, {(uint32_t)loc});
			iface.push_back(id);
		}
		if (v.decoration(o.first, spv::Decoration::Invariant) >= 0) w.decorate(c.out, spv::Decoration::Invariant);
		if (v.decoration(o.first, spv::Decoration::Flat) >= 0) w.decorate(c.out, spv::Decoration::Flat);
		copies.push_back(c);
	}
	std::vector<uint32_t> weights;
	for (auto &i : f.in) {
		auto n = f.names.find(i.first);
		if (n == f.names.end() || n->second != kBaryName) continue;
		weights.push_back(w.variable(spv::StorageClass::Output, tF3));
		w.decorate(weights.back(), spv::Decoration::Location, {(uint32_t)f.decoration(i.first, spv::Decoration::Location)});
		iface.push_back(weights.back());
	}
	// with a geometry shader in the pipeline, a fragment function's [[primitive_id]] is what that shader wrote
	const uint32_t primIn = w.variable(spv::StorageClass::Input, tI), primOut = w.variable(spv::StorageClass::Output, tI);
	for (uint32_t id : {primIn, primOut}) w.decorate(id, spv::Decoration::BuiltIn, {(uint32_t)spv::BuiltIn::PrimitiveId}), iface.push_back(id);

	Writer::put(w.code, spv::Op::OpFunction, {tVoid, main, 0, tFn});
	Writer::put(w.code, spv::Op::OpLabel, {w.next++});
	const uint32_t prim = w.next++;
	Writer::put(w.code, spv::Op::OpLoad, {tI, prim, primIn});
	for (unsigned k = 0; k < corners; k++) {
		for (auto &c : copies) {
			const uint32_t at = w.next++, x = w.next++;
			Writer::put(w.code, spv::Op::OpAccessChain, {w.type(spv::Op::OpTypePointer, {(uint32_t)spv::StorageClass::Input, c.type}), at, c.in, num(k)});
			Writer::put(w.code, spv::Op::OpLoad, {c.type, x, at});
			Writer::put(w.code, spv::Op::OpStore, {c.out, x});
		}
		const uint32_t corner = w.type(spv::Op::OpConstantComposite, {tF3, k == 0 ? one : zero, k == 1 ? one : zero, k == 2 ? one : zero});
		for (uint32_t o : weights) Writer::put(w.code, spv::Op::OpStore, {o, corner});
		Writer::put(w.code, spv::Op::OpStore, {primOut, prim});
		Writer::put(w.code, spv::Op::OpEmitVertex, {});
	}
	Writer::put(w.code, spv::Op::OpEndPrimitive, {});
	Writer::put(w.code, spv::Op::OpReturn, {});
	Writer::put(w.code, spv::Op::OpFunctionEnd, {});

	for (uint32_t c : w.caps) Writer::put(w.head, spv::Op::OpCapability, {c});
	Writer::put(w.head, spv::Op::OpMemoryModel, {(uint32_t)spv::AddressingModel::Logical, (uint32_t)spv::MemoryModel::GLSL450});
	std::vector<uint32_t> e = {(uint32_t)spv::ExecutionModel::Geometry, main, 0x6e69616d /* "main" */, 0};
	e.insert(e.end(), iface.begin(), iface.end());
	Writer::put(w.head, spv::Op::OpEntryPoint, e);
	auto mode = [&](spv::ExecutionMode m, std::vector<uint32_t> a = {}) { a.insert(a.begin(), {main, (uint32_t)m}); Writer::put(w.head, spv::Op::OpExecutionMode, a); };
	mode(corners == 3 ? spv::ExecutionMode::Triangles : corners == 2 ? spv::ExecutionMode::InputLines : spv::ExecutionMode::InputPoints);
	mode(spv::ExecutionMode::Invocations, {1});
	mode(corners == 3 ? spv::ExecutionMode::OutputTriangleStrip : corners == 2 ? spv::ExecutionMode::OutputLineStrip : spv::ExecutionMode::OutputPoints);
	mode(spv::ExecutionMode::OutputVertices, {corners});
	spirv = {spv::MagicNumber, vertex[1], 0, w.next, 0};
	for (auto *p : {&w.head, &w.decos, &w.types, &w.code}) spirv.insert(spirv.end(), p->begin(), p->end());
	return true;
}

}
