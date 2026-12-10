<script setup lang="ts">
import { useResizeObserver } from "@vueuse/core"
import { nextTick, onMounted, shallowRef, useTemplateRef, watch } from "vue"

/**
 * The tabs of a page, each at its own address. A line under the open tab slides to the next one
 * when it changes; the first placement does not move, so the page opens calm.
 */
const props = defineProps<{ tabs: readonly { id: string; to: string; text: string }[]; current: string; label: string }>()

const nav = useTemplateRef<HTMLElement>("nav")
const line = shallowRef<{ x: number; width: number }>()
const ready = shallowRef(false)

function place() {
  const open = nav.value?.querySelector<HTMLElement>('[aria-current="page"]')
  if (open) line.value = { x: open.offsetLeft, width: open.offsetWidth }
}

onMounted(async () => {
  place()
  await nextTick()
  // Moves from here on are animated.
  requestAnimationFrame(() => { ready.value = true })
})
watch(() => props.current, async () => {
  await nextTick()
  place()
  nav.value?.querySelector<HTMLElement>('[aria-current="page"]')?.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" })
})
// Fonts that load late and a changing width move the tabs.
useResizeObserver(nav, place)
</script>

<template>
  <nav ref="nav" class="page-tabs" :aria-label="label" :data-ready="ready || undefined">
    <RouterLink v-for="tab in tabs" :key="tab.id" class="page-tab" :to="tab.to" :aria-current="current === tab.id ? 'page' : undefined">{{ tab.text }}</RouterLink>
    <span v-if="line" class="page-tab-line" aria-hidden="true" :style="{ width: `${line.width}px`, transform: `translateX(${line.x}px)` }" />
  </nav>
</template>
