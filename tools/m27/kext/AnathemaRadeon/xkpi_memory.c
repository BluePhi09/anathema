/* SPDX-License-Identifier: MIT */
/* Memory of the GPU's that a program may map (every GEM_CREATE without NO_CPU_ACCESS): pages that belong to a memory object of XNU's,
 * wired while the buffer lives and entered into it as a scatter list; amdgpu never allocates or moves them. A program can take a mapping
 * of its own twice (mach_vm_remap, a memory entry sent to another process, minherit and fork), and nothing tells the driver. TTM's
 * pages and video memory are the driver's to hand on, so such a mapping would outlive them and show the next owner's data, or XNU
 * panics as it frees the page. These pages go back when the last mapping anywhere is gone; until then the buffer's end only unwires
 * them.
 * shortcut: a buffer that asked for video memory and may be mapped lies in system memory, the same DRAM on an APU. A card of its own
 * needs mappings of its video memory that the driver can take back. */
#ifndef XKPI_MEMORY_TEST	/* tests/memory_test.c brings stand-ins */
#include "amdgpu.h"
#include "amdgpu_object.h"
#include <drm/ttm/ttm_bo.h>
#include <drm/ttm/ttm_tt.h>
#endif
#include "xb/xb.h"

struct shared {
	struct sg_table sgt;	/* first: bo->tbo.sg points to it */
	void *memory;		/* the IOMemoryDescriptor, wired */
	uint64_t bytes;
};
/* shortcut: one limit for all programs together; per program when one ever starves the rest */
static atomic64_t made_bytes;

/* takes memory over; NULL: it stays the caller's */
static struct shared *
shared_new(void *memory, uint64_t bytes, uint64_t limit)
{
	struct shared *s = NULL;
	struct scatterlist *sg;
	uint64_t *runs = NULL;
	unsigned int i, n;

	if (bytes > limit)
		return (NULL);
	if (atomic64_add_return(bytes, &made_bytes) > (int64_t)limit)
		goto fail;
	n = xb_memory_runs(memory, bytes, NULL);
	if (n == 0)
		goto fail;
	runs = kvmalloc_array(n, 2 * sizeof(*runs), GFP_KERNEL);
	s = kzalloc(sizeof(*s), GFP_KERNEL);
	if (runs == NULL || s == NULL || xb_memory_runs(memory, bytes, runs) != n || sg_alloc_table(&s->sgt, n, GFP_KERNEL) != 0)
		goto fail;
	for_each_sg(s->sgt.sgl, sg, n, i) {
		sg->dma_address = runs[2 * i];
		sg->length = sg_dma_len(sg) = runs[2 * i + 1];
	}
	kvfree(runs);
	s->memory = memory;
	s->bytes = bytes;
	return (s);
fail:
	atomic64_sub(bytes, &made_bytes);
	kvfree(runs);
	kfree(s);
	return (NULL);
}

static void
shared_free(struct shared *s)
{
	xb_memory_release(s->memory);
	atomic64_sub(s->bytes, &made_bytes);
	sg_free_table(&s->sgt);
	kfree(s);
}

static struct shared *
shared_of(struct amdgpu_bo *bo)
{
	if (bo->tbo.sg == NULL || bo->tbo.base.import_attach != NULL)
		return (NULL);
	return (container_of(bo->tbo.sg, struct shared, sgt));
}

/* moves a buffer into GTT, where amdgpu puts a new one too. The reservation is held. */
static int
bind(struct amdgpu_bo *bo)
{
	struct ttm_operation_ctx ctx = { .interruptible = true, .resv = bo->tbo.base.resv };

	amdgpu_bo_placement_from_domain(bo, AMDGPU_GEM_DOMAIN_GTT);
	return (ttm_bo_validate(&bo->tbo, &bo->placement, &ctx));
}

/* amdgpu_gem.c's amdgpu_bo_create_user (build.py): a new buffer. Kernel buffers and imports pass through.
 * It stays an ordinary buffer with a table of pages from outside, as amdgpu makes one of a USERPTR (amdgpu_ttm_tt_set_userptr). Not
 * ttm_bo_type_sg: such a buffer keeps the reservation it shares with its address space (VM_ALWAYS_VALID) until it is gone, and its
 * end would wait for everything that address space ever submits. */
int xkpi_s_amdgpu_bo_create_user(struct amdgpu_device *adev, struct amdgpu_bo_param *bp, struct amdgpu_bo_user **out);
int
xkpi_s_amdgpu_bo_create_user(struct amdgpu_device *adev, struct amdgpu_bo_param *bp, struct amdgpu_bo_user **out)
{
	const uint64_t limit = xb_mem_bytes() / 2;	/* TTM's own */
	struct amdgpu_bo *bo;
	struct shared *s;
	void *memory;
	int r;

	if (bp->type != ttm_bo_type_device || (bp->flags & AMDGPU_GEM_CREATE_NO_CPU_ACCESS) ||
	    !(bp->domain & (AMDGPU_GEM_DOMAIN_VRAM | AMDGPU_GEM_DOMAIN_GTT | AMDGPU_GEM_DOMAIN_CPU)))
		return (amdgpu_bo_create_user(adev, bp, out));
	if (bp->size == 0)
		return (-EINVAL);
	if (bp->size > limit)
		return (-ENOMEM);
	bp->size = roundup(bp->size, PAGE_SIZE);
	memory = xb_memory_alloc(bp->size);
	if (memory == NULL)
		return (-ENOMEM);
	s = shared_new(memory, bp->size, limit);
	if (s == NULL) {
		xb_memory_release(memory);
		return (-ENOMEM);
	}
	bp->domain = AMDGPU_GEM_DOMAIN_CPU;	/* no pages of TTM's yet */
	bp->preferred_domain = AMDGPU_GEM_DOMAIN_GTT;
	/* write-back and snooped; a discardable buffer would come back with pages of TTM's */
	bp->flags &= ~(AMDGPU_GEM_CREATE_CPU_ACCESS_REQUIRED | AMDGPU_GEM_CREATE_CPU_GTT_USWC | AMDGPU_GEM_CREATE_DISCARDABLE);
	r = amdgpu_bo_create_user(adev, bp, out);
	if (r != 0) {
		shared_free(s);
		return (r);
	}
	bo = &(*out)->bo;
	bo->tbo.sg = bo->tbo.ttm->sg = &s->sgt;
	bo->tbo.ttm->page_flags |= TTM_TT_FLAG_EXTERNAL;
	if (bp->resv != NULL)
		r = bind(bo);
	else if ((r = amdgpu_bo_reserve(bo, false)) == 0) {
		r = bind(bo);
		amdgpu_bo_unreserve(bo);
	}
	if (r != 0)
		amdgpu_bo_unref(&bo);	/* and s with it */
	return (r);
}

/* the memory a program may map for this buffer, or NULL */
void *xkpi_memory_of(struct amdgpu_bo *bo);
void *
xkpi_memory_of(struct amdgpu_bo *bo)
{
	struct shared *s = shared_of(bo);

	return (s != NULL ? s->memory : NULL);
}

/* amdgpu_bo_destroy's last step (build.py), after the GPU's last fence: nothing uses the buffer any more */
void xkpi_s_drm_gem_object_release(struct drm_gem_object *obj);
void
xkpi_s_drm_gem_object_release(struct drm_gem_object *obj)
{
	struct amdgpu_bo *bo = gem_to_amdgpu_bo(obj);
	struct shared *s = shared_of(bo);

	drm_gem_object_release(obj);
	if (s == NULL)
		return;
	bo->tbo.sg = NULL;
	shared_free(s);
}

/* amdgpu_object.c's ttm_bo_kmap (build.py): amdgpu reads a program's buffer itself only to check a video job. There are no struct
 * pages behind these. shortcut: such a job is refused; map the descriptor into the kernel when programs get the video engine */
int xkpi_s_ttm_bo_kmap(struct ttm_buffer_object *tbo, unsigned long start, unsigned long n, struct ttm_bo_kmap_obj *map);
int
xkpi_s_ttm_bo_kmap(struct ttm_buffer_object *tbo, unsigned long start, unsigned long n, struct ttm_bo_kmap_obj *map)
{
	return (tbo->sg != NULL ? -EPERM : ttm_bo_kmap(tbo, start, n, map));
}
