// SPDX-License-Identifier: MIT
// shared_format.h: the file of pipelines compiled ahead, /Library/Anathema/Shaders-MARK/VENDOR-DEVICE-UUID.anapc.
// shaderjob.mm writes it as root, shared.mm reads it in every program that uses Metal. The driver believes what is in it (it
// checks a header and lengths, no more), so all safety lies in who can write it: root, and root's job takes nothing from anybody.
// Layout: header, index (sorted by key), entries. An entry is what vkGetPipelineCacheData gives for a cache with one pipeline.
#pragma once
#include <CommonCrypto/CommonDigest.h>
#include <stdint.h>

#define ANA_SHARED_DIR "/Library/Anathema/Shaders-" ANA_METAL_MARK
static const char kAnaSharedMagic[8] = {'a', 'n', 'a', 'p', 'c', 's', 'h', '4'};
static const uint32_t kAnaSharedMaxEntries = 20000, kAnaSharedMaxEntry = 32u << 20;
static const uint64_t kAnaSharedMaxFile = 512ull << 20;

// The driver the entries were made with. The build id alone is not enough: changing or signing a file leaves it as it is.
// Only what nobody but root can change: any user may make and remove a hard link to the driver, and that alone gives it a new ctime.
struct AnaDriverId {
	uint8_t uuid[16]; // LC_UUID of the image that is loaded
	uint64_t size, inode;
	int64_t mtime, mtimeNs;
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
	uint32_t again; // starts of root's job that lost a line to something outside (a helper killed for memory); "next" is then that line
	uint32_t rest, zero; // 1: the first stage is over, what is left is done while nobody uses the PC. 0: macOS ended in the middle of it
	uint8_t indexSha[32]; // of this header, with zeros here, and the index
};

struct AnaSharedEntry {
	uint8_t key[32];
	uint64_t offset;
	uint32_t size, zero;
	uint64_t what; // the same key with the functions before translation in it: only to notice a pipeline that should have been found
	uint8_t sha[32];
};

static inline void anaIndexSha(AnaSharedHeader h, const AnaSharedEntry *index, uint8_t out[32])
{
	for (uint8_t &b : h.indexSha) b = 0;
	CC_SHA256_CTX c;
	CC_SHA256_Init(&c);
	CC_SHA256_Update(&c, &h, sizeof h);
	CC_SHA256_Update(&c, index, (CC_LONG)(h.count * sizeof *index));
	CC_SHA256_Final(out, &c);
}
