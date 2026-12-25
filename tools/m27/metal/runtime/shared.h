// SPDX-License-Identifier: MIT
// shared.h: Vulkan pipelines, made from the shared file of compiled ones where it has them (shared_format.h).
#pragma once
#include "vk.h"
#include <array>
#include <functional>
#include <string>

#define ANA_SHADERJOB "metalshaders" // shaderjob.mm's name
struct AnaDriverId;
bool anaDriverId(const char *path, const void *inImage, AnaDriverId &id); // the driver file and the image it was loaded as

using AnaHash = std::array<uint8_t, 32>;
AnaHash anaHash(const void *p, size_t n);

// Takes the names out of a module, its entry point becomes "main": CoreAnimation gives the same function several names, and to the
// drivers' caches and ours each would be a shader of its own.
void anaNameless(std::vector<uint32_t> &spv);

// Quick and rough, for noticing only: what is taken from the file is never chosen by it.
uint64_t anaRough(uint64_t seed, const void *p, size_t n);

// One of the two create infos. modules: the SPIR-V hash of each stage, in the order of the stages; airs: anaRough of what each was
// translated from. A translator that gives one function two codes makes the file useless without anybody seeing it (it happened, by the
// order of addresses): a miss whose functions and state are in the file is counted and logged. name is for the log.
VkResult anaMakePipeline(AnaVk *vk, const VkGraphicsPipelineCreateInfo *g, const VkComputePipelineCreateInfo *c, const AnaHash *modules, const uint64_t *airs,
                         VkPipeline *out, const char *name);

// shaderjob.mm only: from now on every pipeline is compiled into a cache of its own, whose contents are given out here
using AnaCollect = std::function<void(const AnaHash &key, uint64_t what, const std::vector<char> &data, uint64_t ns)>;
void anaCollectPipelines(AnaCollect f);
