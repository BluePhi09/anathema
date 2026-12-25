// SPDX-License-Identifier: MIT
// recorder.mm: writes down which pipelines a program makes, for the list of pipelines compiled ahead (shaderlist.txt). Only in a
// build with RECORD=1 (-DANA_RECORDER), never in one for users. One file per process in /private/var/tmp/anarec, which the test makes.
//   v MS THREAD formats... topology fill clip | recipe      a Vulkan pipeline for drawing, as shared.h's reader looks it up
//   c MS THREAD x y z [length...] | function                one for computing
//   t MS function                                           a translation
// A function is HASH:NAME or HASH:NAME[constants]; HASH is the first half of the SHA-256 of its AIR (of the plain function's, with constants).
#ifdef ANA_RECORDER
#import "recorder.h"
#include <CommonCrypto/CommonDigest.h>
#include <fcntl.h>
#include <objc/runtime.h>
#include <pthread.h>
#include <sstream>

// CoreAnimation makes most of its shaders from a few functions with up to 70 constants and gives each a name of its own
// (TimgXc_Isrc), under which the library has nothing. In the list such a function is NAME[constants], see noteFunction. The values can
// be set but not read, so while a list is made they are noted as they are set, and kept with the function made from them.
static char kConstants, kMadeFrom;

static size_t constantSize(NSUInteger type)
{
	const struct { NSUInteger first; size_t size; } kinds[] = { { MTLDataTypeFloat, 4 }, { MTLDataTypeHalf, 2 }, { MTLDataTypeInt, 4 }, { MTLDataTypeUInt, 4 }, { MTLDataTypeShort, 2 },
		{ MTLDataTypeUShort, 2 }, { MTLDataTypeChar, 1 }, { MTLDataTypeUChar, 1 }, { MTLDataTypeBool, 1 } };
	for (const auto &k : kinds)
		if (type >= k.first && type < k.first + 4) return k.size * (type - k.first == 2 ? 4 : type - k.first + 1); // three take the room of four
	return 0;
}

static void noteConstant(id values, NSString *key, const void *p, NSUInteger type)
{
	const size_t n = constantSize(type);
	NSMutableDictionary *d = objc_getAssociatedObject(values, &kConstants);
	if (!d) objc_setAssociatedObject(values, &kConstants, d = [NSMutableDictionary dictionary], OBJC_ASSOCIATION_RETAIN);
	NSMutableString *v = [NSMutableString stringWithFormat:@"%lu:", (unsigned long)type];
	for (size_t i = 0; i < n; i++) [v appendFormat:@"%02x", ((const uint8_t *)p)[i]];
	@synchronized (d) { d[key] = v; }
}

// "NAME[*,constant:type:bytes,...]", by name; * = all others the function has are zero. Without * the others are not set at all.
static std::string hashOf(id<MTLFunction> f)
{
	if (!f) return "-";
	std::vector<uint8_t> v = anaFunctionAIR(f);
	unsigned char d[32];
	CC_SHA256(v.data(), (CC_LONG)v.size(), d);
	char s[33];
	for (int i = 0; i < 16; i++) snprintf(s + 2 * i, 3, "%02x", d[i]);
	return s;
}

static void noteFunction(id<MTLLibrary> l, id<MTLFunction> f, NSString *base, MTLFunctionConstantValues *values)
{
	NSDictionary *d = f && values ? objc_getAssociatedObject(values, &kConstants) : nil;
	if (!d) return;
	id<MTLFunction> plain = [l newFunctionWithName:base];
	NSDictionary<NSString *, MTLFunctionConstant *> *all = plain.functionConstantsDictionary;
	NSMutableArray *set = [NSMutableArray array], *notZero = [NSMutableArray arrayWithObject:@"*"];
	bool whole = true;
	@synchronized (d) {
		for (NSString *k in [all.allKeys sortedArrayUsingSelector:@selector(compare:)]) {
			NSString *v = d[k] ?: d[@(all[k].index).stringValue];
			if (!v) {
				whole = false;
				continue;
			}
			NSString *one = [NSString stringWithFormat:@"%@:%@", k, v];
			[set addObject:one];
			if ([[v componentsSeparatedByString:@":"][1] stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"0"]].length) [notZero addObject:one];
		}
	}
	objc_setAssociatedObject(f, &kMadeFrom, [NSString stringWithFormat:@"%s:%@[%@]", hashOf(plain).c_str(), base, [whole ? notZero : set componentsJoinedByString:@","]], OBJC_ASSOCIATION_RETAIN);
}

template <typename F> static void hook(Class c, SEL s, F block(IMP)) // block(old) gives the new method
{
	Method m = class_getInstanceMethod(c, s);
	if (!m) return;
	IMP now = imp_implementationWithBlock(block(method_getImplementation(m)));
	if (!class_addMethod(c, s, now, method_getTypeEncoding(m))) method_setImplementation(m, now);
}

@interface NSObject (AnaLibraryPrivate)
- (id)newFunctionWithName:(NSString *)n constantValues:(id)k functionCache:(id)c specializedName:(NSString *)s error:(NSError **)e;
- (void)newFunctionWithName:(NSString *)n constantValues:(id)k functionCache:(id)c specializedName:(NSString *)s completionHandler:(id)h;
- (id)newSpecializedFunctionWithDescriptorInternal:(id)d destinationArchive:(id)a functionCache:(id)c error:(NSError **)e;
- (void)newFunctionWithDescriptor:(id)d destinationArchive:(id)a functionCache:(id)c completionHandler:(id)h;
@end

static void noteConstants(AnaDevice *dev)
{
	typedef id (*Kept1)(id, SEL, NSZone *) NS_RETURNS_RETAINED;
	typedef id (*Kept2)(id, SEL, NSString *, MTLFunctionConstantValues *, NSError **) NS_RETURNS_RETAINED;
	typedef id (*Kept3)(id, SEL, MTLFunctionDescriptor *, NSError **) NS_RETURNS_RETAINED;
	const Class v = object_getClass([MTLFunctionConstantValues new]); // a private subclass
	typedef void (^One)(id, const void *, NSUInteger, NSUInteger);
	hook<One>(v, @selector(setConstantValue:type:atIndex:), [](IMP old) -> One { return ^(id o, const void *p, NSUInteger type, NSUInteger i) {
		noteConstant(o, @(i).stringValue, p, type);
		((void (*)(id, SEL, const void *, NSUInteger, NSUInteger))old)(o, @selector(setConstantValue:type:atIndex:), p, type, i);
	}; });
	typedef void (^Many)(id, const void *, NSUInteger, NSRange);
	hook<Many>(v, @selector(setConstantValues:type:withRange:), [](IMP old) -> Many { return ^(id o, const void *p, NSUInteger type, NSRange r) {
		for (NSUInteger i = 0; i < r.length; i++) noteConstant(o, @(r.location + i).stringValue, (const uint8_t *)p + i * constantSize(type), type);
		((void (*)(id, SEL, const void *, NSUInteger, NSRange))old)(o, @selector(setConstantValues:type:withRange:), p, type, r);
	}; });
	typedef void (^Named)(id, const void *, NSUInteger, NSString *);
	hook<Named>(v, @selector(setConstantValue:type:withName:), [](IMP old) -> Named { return ^(id o, const void *p, NSUInteger type, NSString *n) {
		noteConstant(o, n, p, type);
		((void (*)(id, SEL, const void *, NSUInteger, NSString *))old)(o, @selector(setConstantValue:type:withName:), p, type, n);
	}; });
	typedef void (^Reset)(id);
	hook<Reset>(v, @selector(reset), [](IMP old) -> Reset { return ^(id o) {
		objc_setAssociatedObject(o, &kConstants, nil, OBJC_ASSOCIATION_RETAIN);
		((void (*)(id, SEL))old)(o, @selector(reset));
	}; });
	typedef id (^Copy)(id, NSZone *) NS_RETURNS_RETAINED;
	hook<Copy>(v, @selector(copyWithZone:), [](IMP old) -> Copy { return ^id(id o, NSZone *z) NS_RETURNS_RETAINED {
		id n = ((Kept1)old)(o, @selector(copyWithZone:), z);
		if (NSDictionary *d = n == o ? nil : objc_getAssociatedObject(o, &kConstants)) objc_setAssociatedObject(n, &kConstants, [d mutableCopy], OBJC_ASSOCIATION_RETAIN);
		return n;
	}; });
	id<MTLLibrary> l = [dev newLibraryWithURL:[NSURL fileURLWithPath:@"/System/Library/Frameworks/QuartzCore.framework/Resources/default.metallib"] error:nil];
	if (!l) return;
	const Class c = object_getClass(l);
	// every way to a function with constants. A name and values, or a descriptor, which has both
	typedef id (^ByName)(id, NSString *, MTLFunctionConstantValues *, NSError **) NS_RETURNS_RETAINED;
	hook<ByName>(c, @selector(newFunctionWithName:constantValues:error:), [](IMP old) -> ByName { return ^id(id o, NSString *n, MTLFunctionConstantValues *k, NSError **e) NS_RETURNS_RETAINED {
		id f = ((Kept2)old)(o, @selector(newFunctionWithName:constantValues:error:), n, k, e);
		noteFunction(o, f, n, k);
		return f;
	}; });
	typedef id (^ByNameCached)(id, NSString *, MTLFunctionConstantValues *, id, NSString *, NSError **) NS_RETURNS_RETAINED;
	typedef id (*ByNameCachedF)(id, SEL, NSString *, MTLFunctionConstantValues *, id, NSString *, NSError **) NS_RETURNS_RETAINED;
	hook<ByNameCached>(c, @selector(newFunctionWithName:constantValues:functionCache:specializedName:error:), [](IMP old) -> ByNameCached { return ^id(id o, NSString *n, MTLFunctionConstantValues *k, id cache, NSString *as, NSError **e) NS_RETURNS_RETAINED {
		id f = ((ByNameCachedF)old)(o, @selector(newFunctionWithName:constantValues:functionCache:specializedName:error:), n, k, cache, as, e);
		noteFunction(o, f, n, k);
		return f;
	}; });
	typedef id (^ByDescriptor)(id, MTLFunctionDescriptor *, NSError **) NS_RETURNS_RETAINED;
	hook<ByDescriptor>(c, @selector(newFunctionWithDescriptor:error:), [](IMP old) -> ByDescriptor { return ^id(id o, MTLFunctionDescriptor *d, NSError **e) NS_RETURNS_RETAINED {
		id f = ((Kept3)old)(o, @selector(newFunctionWithDescriptor:error:), d, e);
		noteFunction(o, f, d.name, d.constantValues);
		return f;
	}; });
	typedef id (^ByDescriptorCached)(id, MTLFunctionDescriptor *, id, id, NSError **) NS_RETURNS_RETAINED;
	typedef id (*ByDescriptorCachedF)(id, SEL, MTLFunctionDescriptor *, id, id, NSError **) NS_RETURNS_RETAINED;
	hook<ByDescriptorCached>(c, @selector(newSpecializedFunctionWithDescriptorInternal:destinationArchive:functionCache:error:), [](IMP old) -> ByDescriptorCached { return ^id(id o, MTLFunctionDescriptor *d, id archive, id cache, NSError **e) NS_RETURNS_RETAINED {
		id f = ((ByDescriptorCachedF)old)(o, @selector(newSpecializedFunctionWithDescriptorInternal:destinationArchive:functionCache:error:), d, archive, cache, e);
		noteFunction(o, f, d.name, d.constantValues);
		return f;
	}; });
	typedef void (^Done)(id<MTLFunction>, NSError *);
	typedef void (^ByNameLater)(id, NSString *, MTLFunctionConstantValues *, Done);
	hook<ByNameLater>(c, @selector(newFunctionWithName:constantValues:completionHandler:), [](IMP old) -> ByNameLater { return ^(id o, NSString *n, MTLFunctionConstantValues *k, Done done) {
		MTLFunctionConstantValues *mine = [k copy];
		((void (*)(id, SEL, NSString *, MTLFunctionConstantValues *, Done))old)(o, @selector(newFunctionWithName:constantValues:completionHandler:), n, k, ^(id<MTLFunction> f, NSError *e) { noteFunction(o, f, n, mine); done(f, e); });
	}; });
	typedef void (^ByNameCachedLater)(id, NSString *, MTLFunctionConstantValues *, id, NSString *, Done);
	hook<ByNameCachedLater>(c, @selector(newFunctionWithName:constantValues:functionCache:specializedName:completionHandler:), [](IMP old) -> ByNameCachedLater { return ^(id o, NSString *n, MTLFunctionConstantValues *k, id cache, NSString *as, Done done) {
		MTLFunctionConstantValues *mine = [k copy];
		((void (*)(id, SEL, NSString *, MTLFunctionConstantValues *, id, NSString *, Done))old)(o, @selector(newFunctionWithName:constantValues:functionCache:specializedName:completionHandler:), n, k, cache, as, ^(id<MTLFunction> f, NSError *e) { noteFunction(o, f, n, mine); done(f, e); });
	}; });
	typedef void (^ByDescriptorLater)(id, MTLFunctionDescriptor *, id, id, Done);
	hook<ByDescriptorLater>(c, @selector(newFunctionWithDescriptor:destinationArchive:functionCache:completionHandler:), [](IMP old) -> ByDescriptorLater { return ^(id o, MTLFunctionDescriptor *d, id archive, id cache, Done done) {
		MTLFunctionDescriptor *mine = [d copy];
		((void (*)(id, SEL, MTLFunctionDescriptor *, id, id, Done))old)(o, @selector(newFunctionWithDescriptor:destinationArchive:functionCache:completionHandler:), d, archive, cache, ^(id<MTLFunction> f, NSError *e) { noteFunction(o, f, mine.name, mine.constantValues); done(f, e); });
	}; });
	typedef void (^ByDescriptorPublic)(id, MTLFunctionDescriptor *, Done);
	hook<ByDescriptorPublic>(c, @selector(newFunctionWithDescriptor:completionHandler:), [](IMP old) -> ByDescriptorPublic { return ^(id o, MTLFunctionDescriptor *d, Done done) {
		MTLFunctionDescriptor *mine = [d copy];
		((void (*)(id, SEL, MTLFunctionDescriptor *, Done))old)(o, @selector(newFunctionWithDescriptor:completionHandler:), d, ^(id<MTLFunction> f, NSError *e) { noteFunction(o, f, mine.name, mine.constantValues); done(f, e); });
	}; });
}

static const char *kindOf(MTLLinkedFunctions *l) { return l.functions.count || l.privateFunctions.count || l.binaryFunctions.count ? " linked" : ""; }

std::string anaFunctionRecipe(id<MTLFunction> f)
{
	if (NSString *made = objc_getAssociatedObject(f, &kMadeFrom)) return made.UTF8String;
	return hashOf(f) + ":" + f.name.UTF8String + (f.functionConstantsDictionary.count ? "[?]" : "");
}

std::string anaRecipe(MTLRenderPipelineDescriptor *d)
{
	std::ostringstream o;
	o << anaFunctionRecipe(d.vertexFunction) << ' ' << (d.fragmentFunction ? anaFunctionRecipe(d.fragmentFunction) : "-") << ' ' << d.rasterSampleCount << ' '
	  << d.inputPrimitiveTopology << ' ' << (int)d.rasterizationEnabled << ' ' << (int)d.alphaToCoverageEnabled << ' ' << (int)d.alphaToOneEnabled << ' '
	  << d.depthAttachmentPixelFormat << ' ' << d.stencilAttachmentPixelFormat;
	for (NSUInteger i = 0; i < 8; i++) {
		MTLRenderPipelineColorAttachmentDescriptor *c = d.colorAttachments[i];
		if (c.pixelFormat == MTLPixelFormatInvalid) continue;
		o << " c " << i << ' ' << c.pixelFormat << ' ' << (int)c.blendingEnabled << ' ' << c.rgbBlendOperation << ' ' << c.alphaBlendOperation << ' '
		  << c.sourceRGBBlendFactor << ' ' << c.destinationRGBBlendFactor << ' ' << c.sourceAlphaBlendFactor << ' ' << c.destinationAlphaBlendFactor << ' '
		  << c.writeMask;
	}
	if (MTLVertexDescriptor *v = d.vertexDescriptor)
		for (NSUInteger i = 0; i < 31; i++) {
			MTLVertexAttributeDescriptor *a = v.attributes[i];
			MTLVertexBufferLayoutDescriptor *l = v.layouts[i];
			if (a.format != MTLVertexFormatInvalid) o << " a " << i << ' ' << a.format << ' ' << a.offset << ' ' << a.bufferIndex;
			if (l.stride) o << " l " << i << ' ' << l.stride << ' ' << l.stepFunction << ' ' << l.stepRate;
		}
	o << kindOf(d.vertexLinkedFunctions) << kindOf(d.fragmentLinkedFunctions);
	return o.str();
}

void anaRecord(const char *kind, uint64_t ns, const std::string &what)
{
	static const int fd = [] {
		char p[256];
		snprintf(p, sizeof p, "/private/var/tmp/anarec/%s.%d", getprogname(), getpid());
		return open(p, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0644);
	}();
	char h[64];
	snprintf(h, sizeof h, "%s %.1f %s ", kind, ns / 1e6, pthread_main_np() ? "main" : "other");
	std::string s = h + what + "\n";
	if (fd >= 0) write(fd, s.data(), s.size());
}

void anaRecordStart(AnaDevice *dev)
{
	static dispatch_once_t once;
	dispatch_once(&once, ^{ noteConstants(dev); });
}
#endif
