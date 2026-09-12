/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2025 shizi <https://github.com/shizi297>
 */

#include <stdint.h>
#include <mm/buddy.h>
#include <mm/pmm.h>
#include <mm/linear_map.h>
#include <mm/vmm_map.h>
#include <klibc.h>
#include <vfs.h>

// 计算要分配的内存大小属于哪个order
static inline uint8_t size_to_order(uint64_t size) {
    // 计算页数量
    uint64_t page_count = (size + PAGE_SIZE - 1)/PAGE_SIZE;
    uint8_t order = 0;

    if (page_count <= 1) return 0;

    /*
     * 计算属于哪个order前
     * 需要先-1
     *
     * 因为在size刚好是2的幂次方时
     * 向上取整时会多算
     * size-1可以确保我们不会多算
     */
    page_count--;

    // 统计右移多少次值会为0
    while (page_count > 0) {
        page_count >>= 1;
        order++;
    }

    return order;
}

void* kheap_alloc_raw(uint64_t size, uint8_t zone) {
    // 确保传入的size是有效的
    if (size == 0) return 0;

    uint8_t order = size_to_order(size);
    uint64_t pfn = 0;

    // 需要的order太大了
    if (order >= MAX_ORDER) return 0;

    /*
     * 查找每个zone
     * 检查是否有我们需要的order
     * 没有就自动向下查找
     *
     * 用int16防止溢出
     */
    for (int16_t current_zone = zone;current_zone >= ZONE_DMA;current_zone--) {
        uint64_t alloc = pmm_alloc_pages(order, current_zone);

        // 分配成功
        if (alloc != 0) {
            pfn = alloc;
            break;
        }
    }

    if (pfn == 0) return 0;

    // 将pfn转换为虚拟地址并返回指针
    return (void *)PHYS_TO_LINEAR(pfn << PAGE_SHIFT);
}

void kheap_free(void *vaddr) {
    if (vaddr == NULL) return;

    // 将虚拟地址转换为物理页帧号
    uintptr_t phys = LINEAR_TO_PHYS((uintptr_t)vaddr);
    uint64_t pfn = phys >> PAGE_SHIFT;

    pmm_free_pages(pfn);
}

void kheap_add_ref_count(void *vaddr) {
    if (vaddr == NULL) return;

    // 将虚拟地址转换为物理页帧号
    uintptr_t phys = LINEAR_TO_PHYS((uintptr_t)vaddr);
    uint64_t pfn = phys >> PAGE_SHIFT;

    pmm_add_ref_count(pfn);
}

void kheap_add_map_count(void *vaddr) {
    if (vaddr == NULL) return;

    // 将虚拟地址转换为物理页帧号
    uintptr_t phys = LINEAR_TO_PHYS((uintptr_t)vaddr);
    uint64_t pfn = phys >> PAGE_SHIFT;

    pmm_add_map_count(pfn);
}

void kheap_sub_map_count(void *vaddr) {
    if (vaddr == NULL) return;

    // 将虚拟地址转换为物理页帧号
    uintptr_t phys = LINEAR_TO_PHYS((uintptr_t)vaddr);
    uint64_t pfn = phys >> PAGE_SHIFT;

    pmm_sub_map_count(pfn);
}

void kheap_zero_map_count(void *vaddr) {
    if (vaddr == NULL) return;

    // 将虚拟地址转换为物理页帧号
    uintptr_t phys = LINEAR_TO_PHYS((uintptr_t)vaddr);
    uint64_t pfn = phys >> PAGE_SHIFT;

    pmm_zero_map_count(pfn);
}

void kheap_set_on_pte_ptr(void *vaddr, uintptr_t pte_ptr) {
    if (vaddr == NULL) return;

    uintptr_t phys = LINEAR_TO_PHYS((uintptr_t)vaddr);
    uint64_t pfn = phys >> PAGE_SHIFT;

    pmm_set_on_pte_ptr(pfn, pte_ptr);
}

uintptr_t kheap_get_on_pte_ptr(void *vaddr) {
    if (vaddr == NULL) return 0;

    uintptr_t phys = LINEAR_TO_PHYS((uintptr_t)vaddr);
    uint64_t pfn = phys >> PAGE_SHIFT;

    return pmm_get_on_pte_ptr(pfn);
}

uint64_t kheap_max_page(void) {
    return pmm_max_page();
}

int vheap_handle_fault(as_t *as, uintptr_t fault_addr, uint32_t access_flags) {
    return vmm_handle_fault(as, fault_addr, access_flags);
}

void *vheap_alloc(
    as_t *as,
    void *addr,
    size_t size,
    vm_prot_t prot,
    uint8_t flags,
    bool alloc
) {
    if (as == NULL || size == 0) return NULL;

    void *aligned_addr = addr;
    if (addr != NULL) {
        aligned_addr = (void *)((uintptr_t)addr & ~(PAGE_SIZE - 1));
    }

    size_t aligned_size = (size + PAGE_SIZE - 1) & ~(PAGE_SIZE - 1);

    kuptr res = vmm_map_anon(
        as,
        (uintptr_t)aligned_addr,
        aligned_size / PAGE_SIZE,
        prot,
        flags,
        NULL,
        alloc
    );

    K_ERR_RESULT(res, NULL);
    return (void *)res.val;
}

void *vheap_file_alloc(
    as_t *as,
    void *addr,
    size_t size,
    vm_prot_t prot,
    uint8_t flags,
    const char *path,
    uint64_t offset,
    const Path *pwd
) {
    if (as == NULL || path == NULL || size == 0) return NULL;

    void *aligned_addr = addr;
    if (addr != NULL) {
        aligned_addr = (void *)((uintptr_t)addr & ~(PAGE_SIZE - 1));
    }

    size_t aligned_size = (size + PAGE_SIZE - 1) & ~(PAGE_SIZE - 1);

    kuptr res = vmm_map_file(
        as,
        (uintptr_t)aligned_addr,
        aligned_size,
        prot,
        flags,
        path,
        offset,
        pwd
    );

    K_ERR_RESULT(res, NULL);
    return (void *)res.val;
}

void vheap_free(as_t *as, void *addr) {
    if (as == NULL || addr == NULL) return;

    // 释放整个映射区域
    vmm_unmap(as, (uintptr_t)addr);
}

void vheap_free_all(as_t *as) {
    if (as == NULL) return;
    vmm_destroy_as(as);
}

void *vheap_map_mmio(uint64_t phy_addr, uint64_t len) {
    uint64_t page_count = (len + PAGE_SIZE - 1) / PAGE_SIZE;

    return (void *)vmm_map_mmio(phy_addr, page_count);
}

void vheap_unmap_mmio(void *virt_addr) {
    (void)virt_addr;

    // TODO

    return;
}

as_t *vheap_create_as(void) {
    return vmm_create_as();
}

void vheap_destroy_as(as_t *as) {
    vmm_destroy_as(as);
}

as_t *vheap_copy_as(as_t *as) {
    return vmm_copy_as(as);
}

void vheap_as_add_ref(as_t *as) {
    vmm_as_add_ref(as);
}

as_t *vheap_get_kernel_as(void) {
    return vmm_get_kernel_as();
}

uintptr_t vheap_get_kernel_pgd(void) {
    return vmm_get_kernel_pgd();
}

uintptr_t vheap_get_as_pgd(as_t *as) {
    return vmm_get_as_pgd(as);
}