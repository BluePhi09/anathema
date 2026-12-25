// locmap: VK_KHR_dynamic_rendering_local_read with attachments that are not in the order of the shader's outputs: output 0 goes to attachment 2, output 1 to
// attachment 0 (write mask RG), attachment 1 gets nothing. Three draws, a barrier inside the rendering before each; output 0 = what attachment 2 holds + 0.25.
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "locmap.h"
#define OK(x) do { VkResult r_ = (x); if (r_) { printf("%s: %d\n", #x, r_); exit(2); } } while (0)
enum { W = 64, H = 64, N = 3 };
static VkDevice d; static VkPhysicalDevice pd;
static uint32_t mem(uint32_t bits, VkMemoryPropertyFlags f)
{
	VkPhysicalDeviceMemoryProperties m; vkGetPhysicalDeviceMemoryProperties(pd, &m);
	for (uint32_t i = 0; i < m.memoryTypeCount; i++) if (bits >> i & 1 && (m.memoryTypes[i].propertyFlags & f) == f) return i;
	exit(3);
}
int main(void)
{
	VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO}; ai.apiVersion = VK_API_VERSION_1_3;
	VkInstanceCreateInfo ii = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO}; ii.pApplicationInfo = &ai; VkInstance in; OK(vkCreateInstance(&ii, 0, &in));
	VkPhysicalDevice pds[8]; uint32_t n = 8; OK(vkEnumeratePhysicalDevices(in, &n, pds)); pd = pds[0];
	VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp); printf("%s\n", pp.deviceName);
	float pr = 1; VkDeviceQueueCreateInfo qi = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, 0, 0, 0, 1, &pr};
	VkPhysicalDeviceDynamicRenderingLocalReadFeaturesKHR lr = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_LOCAL_READ_FEATURES_KHR, 0, 1};
	VkPhysicalDeviceDynamicRenderingFeatures dr = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, &lr, 1};
	const char *xe[] = {"VK_KHR_dynamic_rendering", "VK_KHR_dynamic_rendering_local_read"};
	VkPhysicalDeviceFeatures ft = {0}; ft.independentBlend = 1;
	VkDeviceCreateInfo di = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, &dr, 0, 1, &qi, 0, 0, 2, xe, &ft}; OK(vkCreateDevice(pd, &di, 0, &d));
	VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);
	PFN_vkCmdBeginRendering begin = (void *)vkGetDeviceProcAddr(d, "vkCmdBeginRenderingKHR"); PFN_vkCmdEndRendering end = (void *)vkGetDeviceProcAddr(d, "vkCmdEndRenderingKHR");
	PFN_vkCmdSetRenderingAttachmentLocationsKHR locations = (void *)vkGetDeviceProcAddr(d, "vkCmdSetRenderingAttachmentLocationsKHR");

	VkDescriptorSetLayoutBinding lb = {0, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1, VK_SHADER_STAGE_FRAGMENT_BIT}; VkDescriptorSetLayoutCreateInfo sl = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, 0, 0, 1, &lb}; VkDescriptorSetLayout dl; OK(vkCreateDescriptorSetLayout(d, &sl, 0, &dl));
	VkPipelineLayoutCreateInfo li = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, 0, 0, 1, &dl}; VkPipelineLayout pl; OK(vkCreatePipelineLayout(d, &li, 0, &pl));
	VkDescriptorPoolSize ps = {VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1}; VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, 0, 0, 1, 1, &ps}; VkDescriptorPool pool; OK(vkCreateDescriptorPool(d, &dp, 0, &pool));
	VkDescriptorSetAllocateInfo da = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, 0, pool, 1, &dl}; VkDescriptorSet ds; OK(vkAllocateDescriptorSets(d, &da, &ds));

	VkFormat f[N]; VkImage img[N]; VkImageView v[N]; VkRenderingAttachmentInfo at[N]; VkImageMemoryBarrier ib[N]; VkMemoryRequirements mr;
	for (int i = 0; i < N; i++) {
		f[i] = VK_FORMAT_R8G8B8A8_UNORM;
		VkImageCreateInfo im = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, 0, 0, VK_IMAGE_TYPE_2D, f[i], {W, H, 1}, 1, 1, 1, 0, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT};
		OK(vkCreateImage(d, &im, 0, &img[i])); vkGetImageMemoryRequirements(d, img[i], &mr); VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 0, mr.size, mem(mr.memoryTypeBits, 0)}; VkDeviceMemory m; OK(vkAllocateMemory(d, &ma, 0, &m)); OK(vkBindImageMemory(d, img[i], m, 0));
		VkImageViewCreateInfo iv = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, 0, 0, img[i], VK_IMAGE_VIEW_TYPE_2D, f[i], {0}, {1, 0, 1, 0, 1}}; OK(vkCreateImageView(d, &iv, 0, &v[i]));
		at[i] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, 0, v[i], VK_IMAGE_LAYOUT_RENDERING_LOCAL_READ_KHR, 0, 0, 0, VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_STORE_OP_STORE};
		for (int k = 0; k < 4; k++) at[i].clearValue.color.float32[k] = i == 2 ? 0 : (10 * (4 * i + k + 1)) / 255.f;
		ib[i] = (VkImageMemoryBarrier){VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, 0, 0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0, VK_IMAGE_LAYOUT_RENDERING_LOCAL_READ_KHR, 0, 0, img[i], {1, 0, 1, 0, 1}};
	}
	VkDescriptorImageInfo di2 = {0, v[2], VK_IMAGE_LAYOUT_RENDERING_LOCAL_READ_KHR}; VkWriteDescriptorSet w = {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, 0, ds, 0, 0, 1, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, &di2}; vkUpdateDescriptorSets(d, 1, &w, 0, 0);
	VkBufferCreateInfo bi = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, 0, 0, N * W * H * 4, VK_BUFFER_USAGE_TRANSFER_DST_BIT}; VkBuffer b; OK(vkCreateBuffer(d, &bi, 0, &b)); vkGetBufferMemoryRequirements(d, b, &mr);
	VkMemoryAllocateInfo mb = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 0, mr.size, mem(mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)}; VkDeviceMemory bm; OK(vkAllocateMemory(d, &mb, 0, &bm)); OK(vkBindBufferMemory(d, b, bm, 0)); uint8_t *out; OK(vkMapMemory(d, bm, 0, mr.size, 0, (void **)&out));

	uint32_t map[N] = {1, VK_ATTACHMENT_UNUSED, 0}; VkRenderingAttachmentLocationInfoKHR lo = {VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_LOCATION_INFO_KHR, 0, N, map};
	VkPipelineRenderingCreateInfo ri = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, &lo, 0, N, f};
	VkShaderModuleCreateInfo mi = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, 0, 0, sizeof sh_vert, sh_vert}; VkShaderModule vs, fs; OK(vkCreateShaderModule(d, &mi, 0, &vs)); mi.codeSize = sizeof sh_frag; mi.pCode = sh_frag; OK(vkCreateShaderModule(d, &mi, 0, &fs));
	VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 0, 0, VK_SHADER_STAGE_VERTEX_BIT, vs, "main"}, {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 0, 0, VK_SHADER_STAGE_FRAGMENT_BIT, fs, "main"}};
	VkPipelineVertexInputStateCreateInfo vi = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO}; VkPipelineInputAssemblyStateCreateInfo ia = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, 0, 0, VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
	VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D sc = {{0, 0}, {W, H}}; VkPipelineViewportStateCreateInfo vw = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, 0, 0, 1, &vp, 1, &sc};
	VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO}; rs.lineWidth = 1; VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, 0, 0, VK_SAMPLE_COUNT_1_BIT};
	VkPipelineColorBlendAttachmentState ba[N] = {{0}}; ba[0].colorWriteMask = 3; ba[1].colorWriteMask = ba[2].colorWriteMask = 15; VkPipelineColorBlendStateCreateInfo cb = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO}; cb.attachmentCount = N; cb.pAttachments = ba;
	VkGraphicsPipelineCreateInfo gi = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, &ri, 0, 2, st, &vi, &ia, 0, &vw, &rs, &ms, 0, &cb, 0, pl}; VkPipeline p; OK(vkCreateGraphicsPipelines(d, 0, 1, &gi, 0, &p));

	VkCommandPoolCreateInfo ci = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; OK(vkCreateCommandPool(d, &ci, 0, &cp));
	VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, 0, cp, 0, 1}; VkCommandBuffer c; OK(vkAllocateCommandBuffers(d, &ca, &c)); VkCommandBufferBeginInfo be = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; OK(vkBeginCommandBuffer(c, &be));
	vkCmdPipelineBarrier(c, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, 0, 0, 0, 0, 0, N, ib);
	VkRenderingInfo ro = {VK_STRUCTURE_TYPE_RENDERING_INFO, 0, 0, {{0, 0}, {W, H}}, 1, 0, N, at}; begin(c, &ro); locations(c, &lo);
	vkCmdBindPipeline(c, 0, p); vkCmdBindDescriptorSets(c, 0, pl, 0, 1, &ds, 0, 0);
	for (int i = 0; i < 3; i++) {
		VkMemoryBarrier lb2 = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, 0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_INPUT_ATTACHMENT_READ_BIT};
		vkCmdPipelineBarrier(c, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, VK_DEPENDENCY_BY_REGION_BIT, 1, &lb2, 0, 0, 0, 0); vkCmdDraw(c, 3, 1, 0, 0);
	}
	end(c);
	for (int i = 0; i < N; i++) { ib[i].srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT; ib[i].dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT; ib[i].oldLayout = VK_IMAGE_LAYOUT_RENDERING_LOCAL_READ_KHR; ib[i].newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL; }
	vkCmdPipelineBarrier(c, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, N, ib);
	for (int i = 0; i < N; i++) { VkBufferImageCopy bc = {i * W * H * 4, 0, 0, {1, 0, 0, 1}, {0, 0, 0}, {W, H, 1}}; vkCmdCopyImageToBuffer(c, img[i], VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, b, 1, &bc); }
	OK(vkEndCommandBuffer(c)); VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO}; si.commandBufferCount = 1; si.pCommandBuffers = &c; OK(vkQueueSubmit(q, 1, &si, 0)); OK(vkQueueWaitIdle(q));

	static const int want[N][4] = {{255, 128, 30, 40}, {50, 60, 70, 80}, {191, 191, 191, 191}}; int bad = 0;
	for (int i = 0; i < N; i++) {
		int wrong = 0; uint8_t *o = out + i * W * H * 4; for (int k = 0; k < W * H * 4; k++) wrong += abs(o[k] - want[i][k % 4]) > 1;
		printf("%s attachment %d: %d %d %d %d (want %d %d %d %d), %d bytes wrong\n", wrong ? "FAIL" : "PASS", i, o[0], o[1], o[2], o[3], want[i][0], want[i][1], want[i][2], want[i][3], wrong); bad += wrong;
	}
	return bad != 0;
}
