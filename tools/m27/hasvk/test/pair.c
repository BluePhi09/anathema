// pair: two draws in one pass, the second with another program that takes push constants or, with BDA=1, reads its values through an address in them.
// usage: [BDA=1] [ROBUST2=1] pair [jobs]; the second draw covers 1,024 pixels, each job that shows another number is wrong
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "pair.h"
#define OK(x) do { VkResult r_ = (x); if (r_) { printf("%s: %d\n", #x, r_); exit(2); } } while (0)
static int SF = 17;
enum { W = 64, H = 64 };
static VkDevice d; static VkPhysicalDevice pd;
static uint32_t mem(uint32_t bits, VkMemoryPropertyFlags f) { VkPhysicalDeviceMemoryProperties m; vkGetPhysicalDeviceMemoryProperties(pd, &m); for (uint32_t i = 0; i < m.memoryTypeCount; i++) if (bits >> i & 1 && (m.memoryTypes[i].propertyFlags & f) == f) return i; exit(3); }
static VkPipelineLayout pl; static int bda_; static uint64_t base_; static float *A_; static int at__;
static void push(VkCommandBuffer c, int sf, const float *v) { uint64_t x[2]; if (bda_) { at__ = (at__ + 4) % 16384; for (int i = 0; i < 4; i++) A_[at__ + i] = v[i]; x[0] = x[1] = base_ + at__ * 4; } else for (int i = 0; i < 16; i++) ((char *)x)[i] = ((char *)v)[i]; vkCmdPushConstants(c, pl, sf, 0, 16, x); }
static VkPipeline pipe(const uint32_t *vs, size_t vn, const uint32_t *fs, size_t fn) {
	VkShaderModule m[2]; VkShaderModuleCreateInfo mi = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, 0, 0, vn, vs}; OK(vkCreateShaderModule(d, &mi, 0, &m[0])); mi.codeSize = fn; mi.pCode = fs; OK(vkCreateShaderModule(d, &mi, 0, &m[1]));
	VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 0, 0, VK_SHADER_STAGE_VERTEX_BIT, m[0], "main"}, {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 0, 0, VK_SHADER_STAGE_FRAGMENT_BIT, m[1], "main"}};
	VkPipelineVertexInputStateCreateInfo vi = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO}; VkPipelineInputAssemblyStateCreateInfo ia = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, 0, 0, VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP};
	VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D sc = {{0, 0}, {W, H}}; VkPipelineViewportStateCreateInfo vs_ = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, 0, 0, 1, &vp, 1, &sc};
	VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO}; rs.lineWidth = 1; VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, 0, 0, VK_SAMPLE_COUNT_1_BIT};
	VkPipelineColorBlendAttachmentState ba = {0}; ba.colorWriteMask = 15; VkPipelineColorBlendStateCreateInfo cb = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO}; cb.attachmentCount = 1; cb.pAttachments = &ba;
	VkFormat f = VK_FORMAT_R8G8B8A8_UNORM; VkPipelineRenderingCreateInfo ri = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, 0, 0, 1, &f};
	VkGraphicsPipelineCreateInfo gi = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, &ri, 0, 2, st, &vi, &ia, 0, &vs_, &rs, &ms, 0, &cb, 0, pl}; VkPipeline p; OK(vkCreateGraphicsPipelines(d, 0, 1, &gi, 0, &p)); return p; }
int main(int ac, char **av) { if (getenv("ALL")) SF = VK_SHADER_STAGE_ALL;
	int jobs = ac > 1 ? atoi(av[1]) : 4, bad = 0; VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO}; ai.apiVersion = VK_API_VERSION_1_3; const char *pe[] = {"VK_KHR_portability_enumeration"};
	VkInstanceCreateInfo ii = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO}; ii.pApplicationInfo = &ai; VkInstance in; (void)pe; OK(vkCreateInstance(&ii, 0, &in));
	VkPhysicalDevice pds[8]; uint32_t n = 8; OK(vkEnumeratePhysicalDevices(in, &n, pds)); pd = pds[0]; VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp); printf("%s, driver %x\n", pp.deviceName, pp.driverVersion);
	float pr = 1; VkDeviceQueueCreateInfo qi = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, 0, 0, 0, 1, &pr}; VkPhysicalDeviceDynamicRenderingFeatures dr = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, 0, 1}; const char *xe[] = {"VK_KHR_dynamic_rendering", "VK_EXT_robustness2"}; VkPhysicalDeviceBufferDeviceAddressFeatures af = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES, 0, 1}; dr.pNext = &af; int r2 = getenv("ROBUST2") != 0; VkPhysicalDeviceRobustness2FeaturesEXT rf = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_EXT, 0, 1, 1, 1}; if (r2) af.pNext = &rf;
	VkPhysicalDeviceFeatures ft = {0}; ft.shaderInt64 = 1; ft.robustBufferAccess = getenv("ROBUST") || r2; VkDeviceCreateInfo di = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, &dr, 0, 1, &qi, 0, 0, 1 + r2, xe, &ft}; OK(vkCreateDevice(pd, &di, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);
	PFN_vkCmdBeginRendering begin = (void *)vkGetDeviceProcAddr(d, "vkCmdBeginRenderingKHR"); PFN_vkCmdEndRendering end = (void *)vkGetDeviceProcAddr(d, "vkCmdEndRenderingKHR");
	VkPushConstantRange pcr = {SF, 0, 16}; VkPipelineLayoutCreateInfo li = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, 0, 0, 0, 0, 1, &pcr}; OK(vkCreatePipelineLayout(d, &li, 0, &pl));
	int bda = getenv("BDA") != 0; VkPipeline p1 = pipe(none_vert, sizeof none_vert, quarter_frag, sizeof quarter_frag), p2 = pipe(bda ? bda_vert : push_vert, bda ? sizeof bda_vert : sizeof push_vert, one_frag, sizeof one_frag), p3 = pipe(used_vert, sizeof used_vert, quarter_frag, sizeof quarter_frag);
	VkImageCreateInfo im = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, 0, 0, VK_IMAGE_TYPE_2D, VK_FORMAT_R8G8B8A8_UNORM, {W, H, 1}, 1, 1, 1, 0, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT}; VkImage img; OK(vkCreateImage(d, &im, 0, &img));
	VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, img, &mr); VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 0, mr.size, mem(mr.memoryTypeBits, 0)}; VkDeviceMemory m1, m2; OK(vkAllocateMemory(d, &ma, 0, &m1)); vkBindImageMemory(d, img, m1, 0);
	VkImageViewCreateInfo iv = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, 0, 0, img, VK_IMAGE_VIEW_TYPE_2D, VK_FORMAT_R8G8B8A8_UNORM, {0}, {1, 0, 1, 0, 1}}; VkImageView v; OK(vkCreateImageView(d, &iv, 0, &v));
	VkBufferCreateInfo bi = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, 0, 0, W * H * 4, VK_BUFFER_USAGE_TRANSFER_DST_BIT}; VkBuffer b; OK(vkCreateBuffer(d, &bi, 0, &b)); vkGetBufferMemoryRequirements(d, b, &mr); ma.allocationSize = mr.size; ma.memoryTypeIndex = mem(mr.memoryTypeBits, 6); OK(vkAllocateMemory(d, &ma, 0, &m2)); vkBindBufferMemory(d, b, m2, 0); unsigned char *px; vkMapMemory(d, m2, 0, VK_WHOLE_SIZE, 0, (void **)&px);
	VkBufferCreateInfo b2 = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, 0, 0, 65536, VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT | VK_BUFFER_USAGE_STORAGE_BUFFER_BIT}; VkBuffer ab; OK(vkCreateBuffer(d, &b2, 0, &ab)); vkGetBufferMemoryRequirements(d, ab, &mr); VkMemoryAllocateFlagsInfo fl = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, 0, VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT}; ma.pNext = &fl; ma.allocationSize = mr.size; ma.memoryTypeIndex = mem(mr.memoryTypeBits, 6); VkDeviceMemory m3; OK(vkAllocateMemory(d, &ma, 0, &m3)); vkBindBufferMemory(d, ab, m3, 0); float *A; vkMapMemory(d, m3, 0, VK_WHOLE_SIZE, 0, (void **)&A); VkBufferDeviceAddressInfo da = {VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO, 0, ab}; uint64_t base = vkGetBufferDeviceAddress(d, &da); bda_ = bda; base_ = base; A_ = A;
	VkCommandPoolCreateInfo ci = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; OK(vkCreateCommandPool(d, &ci, 0, &cp));
	for (int mode = 0; mode < 7; mode++) for (int j = 0; j < jobs; j++) { // 5, 6: the constants are pushed before the first draw, never again; 0: the first takes none; 1: the first takes them, too; 2: none, and the second draw twice; 3: none, second, none, second; 4: as 0 with a barrier-free second pipeline bind and new values
		VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, 0, cp, 0, 1}; VkCommandBuffer c; OK(vkAllocateCommandBuffers(d, &ca, &c)); VkCommandBufferBeginInfo be = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(c, &be);
		VkImageMemoryBarrier ib = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, 0, 0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0, 1, 0, 0, img, {1, 0, 1, 0, 1}}; vkCmdPipelineBarrier(c, 1, 0x400, 0, 0, 0, 0, 0, 1, &ib);
		VkRenderingAttachmentInfo at = {VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, 0, v, 1, 0, 0, 0, VK_ATTACHMENT_LOAD_OP_CLEAR, 0}; VkRenderingInfo ri = {VK_STRUCTURE_TYPE_RENDERING_INFO, 0, 0, {{0, 0}, {W, H}}, 1, 0, 1, &at}; begin(c, &ri);
		float off = (j % 2) * .5f, a[4] = {off - .75f, -.5f, 1, 1}, zero[4] = {0}; vkCmdBindPipeline(c, 0, mode == 1 || mode == 6 ? p3 : p1); push(c, SF, mode >= 5 ? a : zero); vkCmdDraw(c, 4, 1, 0, 0);
		vkCmdBindPipeline(c, 0, p2); if (mode < 5) push(c, SF, a); vkCmdDraw(c, 4, 1, 0, 0);
		if (mode == 2) vkCmdDraw(c, 4, 1, 0, 0);
		if (mode == 3) { vkCmdBindPipeline(c, 0, p1); vkCmdDraw(c, 4, 1, 0, 0); vkCmdBindPipeline(c, 0, p2); push(c, SF, a); vkCmdDraw(c, 4, 1, 0, 0); }
		if (mode == 4) { a[3] = 2; push(c, SF, a); vkCmdDraw(c, 4, 1, 0, 0); }
		end(c); ib.oldLayout = 1; ib.newLayout = 6; ib.srcAccessMask = 0x100; ib.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT; ib.oldLayout = VK_IMAGE_LAYOUT_GENERAL; vkCmdPipelineBarrier(c, 0x400, 0x1000, 0, 0, 0, 0, 0, 1, &ib);
		VkBufferImageCopy bc = {0, 0, 0, {1, 0, 0, 1}, {0, 0, 0}, {W, H, 1}}; vkCmdCopyImageToBuffer(c, img, 6, b, 1, &bc); VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, 0, 0x1000, 0x2000}; vkCmdPipelineBarrier(c, 0x1000, 0x4000, 0, 1, &mb, 0, 0, 0, 0); vkEndCommandBuffer(c);
		VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO}; si.commandBufferCount = 1; si.pCommandBuffers = &c; OK(vkQueueSubmit(q, 1, &si, 0)); OK(vkQueueWaitIdle(q)); int n1 = 0, n2 = 0; for (int i = 0; i < W * H; i++) n1 += px[i * 4] == 64, n2 += px[i * 4] == 255; bad += n2 != 1024;
		if (n2 != 1024 || !j) printf("%s mode %d job %d: first %d, second %d\n", n2 == 1024 ? "PASS" : "FAIL", mode, j, n1, n2);
	}
	printf("%d wrong\n", bad); return bad != 0; }
