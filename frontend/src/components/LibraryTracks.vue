<script setup lang="ts">
import { m } from "@/lib/i18n"
import { defaultRangeExtractor, useWindowVirtualizer, type Range, type VirtualItem } from "@tanstack/vue-virtual"
import { useEventListener, useWindowScroll } from "@vueuse/core"
import { computed, nextTick, onMounted, shallowRef, useTemplateRef, watch } from "vue"
import LibraryItem from "@/components/LibraryItem.vue"
import ScrollScrubber from "@/components/ScrollScrubber.vue"
import type { Asset } from "@/lib/api"
import { trackRows, type TrackSort } from "@/lib/library"
import { glideTo } from "@/lib/scroll"

/**
 * Every track in one list, sorted by a field and grouped by its first letter. Only the rows on
 * screen are in the page, so a library of thousands of tracks scrolls and filters quickly.
 * A `focus` track opens at the top of the screen, under its letter, and is marked.
 */
const props = defineProps<{ assets: Asset[]; sort: TrackSort; focus?: string }>()
defineEmits<{ edit: [asset: Asset] }>()

const rows = computed(() => trackRows(props.assets, props.sort))
const queue = computed(() => rows.value.flatMap(row => row.kind === "track" ? [row.asset] : []))
const letters = computed(() => rows.value.flatMap((row, index) => row.kind === "letter" ? [{ letter: row.letter, index }] : []))

// Row heights follow the design tokens: --row-record for tracks, a shorter heading for letters.
const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16
const trackHeight = 3.5 * rem
const letterHeight = 2.5 * rem

const list = useTemplateRef<HTMLElement>("list")
/** Distance from the top of the page to the list, which the window scroll has to pass first. */
const offset = shallowRef(0)
/** The letter heading that sticks to the top while its tracks scroll past. */
const sticky = shallowRef(0)

function measure() {
  if (list.value) offset.value = list.value.getBoundingClientRect().top + window.scrollY
}

function stickyFor(range: Range) {
  let found = 0
  for (const { index } of letters.value) {
    if (index > range.startIndex) break
    found = index
  }
  return found
}

const virtualizer = useWindowVirtualizer(computed(() => ({
  count: rows.value.length,
  estimateSize: (index: number) => rows.value[index]?.kind === "letter" ? letterHeight : trackHeight,
  getItemKey: (index: number) => rows.value[index]?.key ?? index,
  overscan: 8,
  scrollMargin: offset.value,
  rangeExtractor: (range: Range) => {
    sticky.value = stickyFor(range)
    return [...new Set([sticky.value, ...defaultRangeExtractor(range)])].sort((a, b) => a - b)
  },
})))
/** The rows in or near the screen, each with its place in the list. */
const visible = computed(() => virtualizer.value.getVirtualItems().flatMap((item) => {
  const row = rows.value[item.index]
  return row ? [{ item, row }] : []
}))

// The letter at the top of the screen, which the phone's scrubber shows while it drags.
const stickyLetter = computed(() => {
  const row = rows.value[sticky.value]
  return row?.kind === "letter" ? row.letter : undefined
})

// The next letter pushes the stuck one up instead of sliding under it.
const { y: scrollY } = useWindowScroll()
const stickyStyle = computed(() => {
  const next = letters.value.find(entry => entry.index > sticky.value)
  const start = next && virtualizer.value.measurementsCache[next.index]?.start
  const shift = start == null ? 0 : Math.min(0, start - scrollY.value - letterHeight)
  return { height: `${letterHeight}px`, transform: shift ? `translateY(${shift}px)` : undefined }
})

function place(item: VirtualItem) {
  return { height: `${item.size}px`, transform: `translateY(${item.start - offset.value}px)` }
}

function jump(index: number) {
  const target = virtualizer.value.getOffsetForIndex(index, "start")
  if (target) glideTo(target[0])
  else virtualizer.value.scrollToIndex(index, { align: "start" })
}

// The list scrolls to the focus track once, as soon as its row is known.
let focused = false
watch([rows, () => props.focus], async () => {
  const index = rows.value.findIndex(row => row.kind === "track" && row.asset.id === props.focus)
  if (focused || index < 0) return
  focused = true
  await nextTick()
  measure()
  const target = virtualizer.value.getOffsetForIndex(index, "start")
  window.scrollTo({ top: Math.max(0, (target?.[0] ?? 0) - letterHeight) })
}, { immediate: true })

onMounted(measure)
useEventListener(window, "resize", measure)
watch(rows, async () => { await nextTick(); measure() })
</script>

<template>
  <div class="track-browser">
    <ul ref="list" class="library-tracks" :style="{ height: `${virtualizer.getTotalSize()}px` }" :aria-label="m.tracks">
      <template v-for="{ item, row } in visible" :key="row.key">
        <li v-if="row.kind === 'letter'" class="track-letter" :data-sticky="item.index === sticky || undefined" :data-first="item.index === 0 || undefined"
          :style="item.index === sticky ? stickyStyle : place(item)">
          <h3>{{ row.letter }}</h3>
        </li>
        <LibraryItem v-else class="track-list-row" :style="place(item)" :asset="row.asset" :queue="queue" show-album
          :data-focus="row.asset.id === focus || undefined"
          @edit="$emit('edit', $event)" />
      </template>
    </ul>
    <nav class="letter-index" :aria-label="m.jumpToLetter">
      <button v-for="entry in letters" :key="entry.letter" type="button" :aria-label="m.jumpTo(entry.letter)" @click="jump(entry.index)">{{ entry.letter }}</button>
    </nav>
    <ScrollScrubber v-if="queue.length > 40" :label="stickyLetter" />
  </div>
</template>
