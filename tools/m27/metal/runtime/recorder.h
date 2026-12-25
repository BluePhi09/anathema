// SPDX-License-Identifier: MIT
// recorder.h: see recorder.mm. Nothing of it is in a build for users.
#pragma once
#import "runtime.h"
#include <string>
#ifdef ANA_RECORDER
std::string anaRecipe(MTLRenderPipelineDescriptor *d);
std::string anaFunctionRecipe(id<MTLFunction> f);
void anaRecord(const char *kind, uint64_t ns, const std::string &what);
void anaRecordStart(AnaDevice *dev);
#endif
