// SPDX-License-Identifier: MIT
// shared_format.h: the file of pipelines compiled ahead, /Library/Anathema/Shaders-MARK/VENDOR-DEVICE-UUID.anapc.
// shaderjob.mm writes it as root, shared.mm reads it in every program that uses Metal. The driver believes what is in it (it
// checks a header and lengths, no more), so all safety lies in who can write it: root, and root's job takes nothing from anybody.
// Layout: header, index (sorted by key), entries. An entry is what vkGetPipelineCacheData gives for a cache with one pipeline.
#pragma once
#include <stdint.h>

#define ANA_SHARED_DIR "/Library/Anathema/Shaders-" ANA_METAL_MARK
static const char kAnaSharedMagic[8] = {'a', 'n', 'a', 'p', 'c', 's', 'h', '3'};
static const uint32_t kAnaSharedMaxEntries = 20000, kAnaSharedMaxEntry = 32u << 20;
static const uint64_t kAnaSharedMaxFile = 512ull << 20;

// The driver the entries were made with. The build id alone is not enough: changing or signing a file leaves it as it is.
struct AnaDriverId {
	uint8_t uuid[16]; // LC_UUID of the image that is loaded
	uint64_t size, inode;
	int64_t mtime, mtimeNs, ctime, ctimeNs;
};

struct AnaSharedHeader {
	char magic[8];
	char mark[24];
	uint32_t vendor, device;
	uint8_t cacheUuid[16]; // VkPhysicalDeviceProperties.pipelineCacheUUID
	struct AnaDriverId driver;
	uint8_t driverSha[32], listSha[32]; // for shaderjob.mm: does it have to work again?
	char macos[16];
	uint32_t count; // entries; may be 0 while root's job is at work
	uint32_t next, complete; // lines of the list that are done; 1: all of them. Until then programs look for a newer file now and then
	uint8_t indexSha[32];
};

struct AnaSharedEntry {
	uint8_t key[32];
	uint64_t offset;
	uint32_t size, zero;
	uint64_t what; // the same key with the functions before translation in it: only to notice a pipeline that should have been found
	uint8_t sha[32];
};
