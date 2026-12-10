<script setup lang="ts">
import { ChevronsUpDown } from "@lucide/vue"
import { useTimeoutFn, useWindowScroll } from "@vueuse/core"
import { computed, shallowRef, useTemplateRef, watch } from "vue"

/**
 * A handle on the right edge of a phone screen that drags through the whole page, as a
 * scrollbar does, with `label` (where the page is, such as the current letter) beside it while
 * it moves. It shows while the page scrolls and fades out a moment after. Screen readers and
 * keyboards scroll the page itself, so it is hidden from them.
 */
defineProps<{ label?: string }>()

const track = useTemplateRef<HTMLElement>("track")
const { y } = useWindowScroll()
const dragging = shallowRef(false)
const awake = shallowRef(false)
const { start: sleepSoon, stop: stayAwake } = useTimeoutFn(() => { awake.value = false }, 1200, { immediate: false })

const maxScroll = () => Math.max(1, document.documentElement.scrollHeight - window.innerHeight)
const at = computed(() => Math.min(1, Math.max(0, y.value / maxScroll())))

watch(y, () => {
  awake.value = true
  if (!dragging.value) sleepSoon()
})

// Where in the thumb the finger took hold, so the thumb does not jump under it.
let grab = 0
let thumbHeight = 0

function down(event: PointerEvent) {
  const thumb = event.currentTarget as HTMLElement
  thumb.setPointerCapture(event.pointerId)
  const box = thumb.getBoundingClientRect()
  grab = event.clientY - box.top
  thumbHeight = box.height
  dragging.value = true
  stayAwake()
}

function move(event: PointerEvent) {
  if (!dragging.value || !track.value) return
  const box = track.value.getBoundingClientRect()
  const share = (event.clientY - grab - box.top) / Math.max(1, box.height - thumbHeight)
  window.scrollTo({ top: Math.min(1, Math.max(0, share)) * maxScroll(), behavior: "instant" })
}

function up() {
  dragging.value = false
  sleepSoon()
}
</script>

<template>
  <div ref="track" class="scrubber" :data-awake="awake || dragging || undefined" :style="{ '--at': at }" aria-hidden="true">
    <div class="scrubber-thumb" :data-dragging="dragging || undefined"
      @pointerdown="down" @pointermove="move" @pointerup="up" @pointercancel="up">
      <span v-if="dragging && label" class="scrubber-label">{{ label }}</span>
      <ChevronsUpDown :size="14" />
    </div>
  </div>
</template>
