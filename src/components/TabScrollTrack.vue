<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ChevronLeft, ChevronRight } from '@lucide/vue'

const props = withDefaults(
  defineProps<{
    activeKey: string | null
    itemCount: number
    edgeThreshold?: number
    trackClass?: string
  }>(),
  {
    edgeThreshold: 64,
    trackClass: '',
  },
)

const scrollerRef = ref<HTMLElement | null>(null)
const hasOverflow = ref(false)
const canScrollLeft = ref(false)
const canScrollRight = ref(false)

let resizeObserver: ResizeObserver | null = null

function updateOverflow() {
  const scroller = scrollerRef.value
  if (!scroller) return
  const maxScroll = Math.max(0, scroller.scrollWidth - scroller.clientWidth)
  hasOverflow.value = maxScroll > 2
  canScrollLeft.value = scroller.scrollLeft > 2
  canScrollRight.value = scroller.scrollLeft < maxScroll - 2
}

function calcPeekWidth(sibling: HTMLElement | null): number {
  if (!sibling) return 24
  const width = sibling.getBoundingClientRect().width
  return Math.min(120, Math.max(64, Math.round(width * 0.65)))
}

function ensureVisible(
  key: string | null,
  opts: { behavior?: ScrollBehavior; edgePeek?: boolean } = {},
) {
  if (!key) return
  const scroller = scrollerRef.value
  if (!scroller) return

  const items = Array.from(scroller.querySelectorAll<HTMLElement>('[data-tab-key]'))
  const idx = items.findIndex((el) => el.dataset.tabKey === key)
  if (idx < 0) return

  const el = items[idx]
  const prevEl = idx > 0 ? items[idx - 1] : null
  const nextEl = idx < items.length - 1 ? items[idx + 1] : null

  const scrollerRect = scroller.getBoundingClientRect()
  const elRect = el.getBoundingClientRect()
  const elLeft = elRect.left - scrollerRect.left + scroller.scrollLeft
  const elWidth = elRect.width
  const elRight = elLeft + elWidth

  const viewWidth = scroller.clientWidth
  const maxScroll = Math.max(0, scroller.scrollWidth - viewWidth)
  if (maxScroll <= 1 || viewWidth <= 0) return

  const prevPeek = calcPeekWidth(prevEl)
  const nextPeek = calcPeekWidth(nextEl)
  let targetLeft: number | null = null

  if (elWidth >= viewWidth - 16) {
    targetLeft = elLeft - (viewWidth - elWidth) / 2
  } else if (elLeft < scroller.scrollLeft + 4) {
    targetLeft = elLeft - prevPeek
  } else if (elRight > scroller.scrollLeft + viewWidth - 4) {
    targetLeft = elRight + nextPeek - viewWidth
  } else if (opts.edgePeek) {
    const distLeft = elLeft - scroller.scrollLeft
    const distRight = scroller.scrollLeft + viewWidth - elRight
    const nearLeft = distLeft < props.edgeThreshold && (prevEl !== null || scroller.scrollLeft > 2)
    const nearRight =
      distRight < props.edgeThreshold && (nextEl !== null || scroller.scrollLeft < maxScroll - 2)

    if (nearLeft && nearRight) {
      targetLeft = elLeft - (viewWidth - elWidth) / 2
    } else if (nearRight) {
      const desired = elRight + nextPeek - viewWidth
      const maxAllowed = elLeft - 12
      const candidate = Math.min(desired, maxAllowed)
      if (candidate > scroller.scrollLeft + 1) {
        targetLeft = candidate
      }
    } else if (nearLeft) {
      const desired = elLeft - prevPeek
      const minAllowed = elRight + 12 - viewWidth
      const candidate = Math.max(desired, minAllowed)
      if (candidate < scroller.scrollLeft - 1) {
        targetLeft = candidate
      }
    }
  }

  if (targetLeft === null) return
  const clamped = Math.max(0, Math.min(maxScroll, Math.round(targetLeft)))
  if (Math.abs(clamped - scroller.scrollLeft) <= 1) return

  scroller.scrollTo({
    left: clamped,
    behavior: opts.behavior ?? 'smooth',
  })
}

function scrollByPage(direction: -1 | 1) {
  const scroller = scrollerRef.value
  if (!scroller) return
  const step = Math.max(160, Math.round(scroller.clientWidth * 0.65))
  scroller.scrollBy({
    left: direction * step,
    behavior: 'smooth',
  })
}

function handleWheel(e: WheelEvent) {
  const scroller = scrollerRef.value
  if (!scroller) return
  if (scroller.scrollWidth <= scroller.clientWidth + 2) return
  if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
    scroller.scrollLeft += e.deltaY
    e.preventDefault()
  }
}

watch(
  () => [props.activeKey, props.itemCount] as const,
  async ([key]) => {
    await nextTick()
    const overflowBefore = hasOverflow.value
    updateOverflow()
    if (hasOverflow.value !== overflowBefore) {
      await nextTick()
      updateOverflow()
    }
    ensureVisible(key, { behavior: 'smooth', edgePeek: true })
  },
  { flush: 'post' },
)

onMounted(async () => {
  await nextTick()
  updateOverflow()
  if (hasOverflow.value) {
    await nextTick()
    updateOverflow()
  }
  if (props.activeKey) {
    ensureVisible(props.activeKey, { behavior: 'auto', edgePeek: true })
  }
  if (scrollerRef.value && typeof ResizeObserver !== 'undefined') {
    resizeObserver = new ResizeObserver(() => {
      updateOverflow()
    })
    resizeObserver.observe(scrollerRef.value)
  }
})

onBeforeUnmount(() => {
  resizeObserver?.disconnect()
  resizeObserver = null
})

defineExpose({
  ensureVisible,
  updateOverflow,
  getScrollerEl: () => scrollerRef.value,
})
</script>

<template>
  <div class="flex items-center flex-1 min-w-0 h-full">
    <button
      v-if="hasOverflow"
      type="button"
      class="w-[22px] h-full shrink-0 flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] border-r border-[var(--border-subtle)] transition-colors cursor-pointer disabled:opacity-30 disabled:cursor-default disabled:hover:bg-transparent"
      :disabled="!canScrollLeft"
      title="向左滚动标签"
      aria-label="向左滚动标签"
      @click="scrollByPage(-1)"
    >
      <ChevronLeft class="w-3.5 h-3.5" />
    </button>

    <div
      ref="scrollerRef"
      class="flex items-center flex-1 min-w-0 h-full overflow-x-auto no-scrollbar"
      :class="trackClass"
      @scroll="updateOverflow"
      @wheel="handleWheel"
    >
      <slot />
    </div>

    <button
      v-if="hasOverflow"
      type="button"
      class="w-[22px] h-full shrink-0 flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] border-l border-[var(--border-subtle)] transition-colors cursor-pointer disabled:opacity-30 disabled:cursor-default disabled:hover:bg-transparent"
      :disabled="!canScrollRight"
      title="向右滚动标签"
      aria-label="向右滚动标签"
      @click="scrollByPage(1)"
    >
      <ChevronRight class="w-3.5 h-3.5" />
    </button>
  </div>
</template>
