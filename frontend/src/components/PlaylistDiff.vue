<script setup lang="ts" generic="T extends PlaylistEntry">
import { computed, ref, useId, useTemplateRef, watch } from "vue"
import OriginalTrackRow from "@/components/OriginalTrackRow.vue"
import SharedTrackRow from "@/components/SharedTrackRow.vue"
import type { PlaylistEntry } from "@/lib/api"
import { m } from "@/lib/i18n"
import { useMediaQuery } from "@/lib/media"
import { compare, type Cell, type Link } from "@/lib/playlistDiff"
import { useRowDrag } from "@/lib/rowDrag"

// The original and the shared playlist side by side, row for row. Lines join a moved track's
// old and new place, unchanged runs fold away, and the shared side is edited by dragging a
// row's number or with its buttons. On a phone only the shared side shows, with removed tracks
// in place. A playlist that matches its original in full, with every track in the library,
// shows as one plain list; once the owner edits it, the comparison appears without folding
// what the owner was looking at.
const props = defineProps<{
  original: PlaylistEntry[]
  edited: T[]
  originalTitle: string
  disabled: boolean
  label: (entry: PlaylistEntry) => string
  cover: (entry: PlaylistEntry) => string | null | undefined
}>()
const emit = defineEmits<{ move: [from: number, to: number]; remove: [index: number]; restore: [entry: PlaylistEntry, to: number] }>()

const opened = ref(new Set<string>())
const unfolded = ref(false)
watch(() => props.original, () => { opened.value = new Set(); unfolded.value = false })
const whole = computed(() => compare(props.original, props.edited, opened.value, false))
const complete = computed(() => !props.original.some(entry => entry.missing) && !props.edited.some(entry => entry.missing))
// A playlist that matches its original in full is one plain list; nothing is folded away.
const single = computed(() => !whole.value.changed && complete.value)
const comparison = computed(() => single.value || unfolded.value ? whole.value : compare(props.original, props.edited, opened.value, true))
watch(single, (now, before) => { if (before && !now) unfolded.value = true })
const rows = computed(() => comparison.value.rows)
const narrow = useMediaQuery("(max-width: 680px)")
const shared = useTemplateRef<HTMLElement>("shared")
const dropLine = useTemplateRef<HTMLElement>("dropLine")
const { begin, dragging } = useRowDrag(shared, dropLine, (from, to) => emit("move", from, to))
const active = ref<string>()
const gradient = useId()

// Stable handlers keep unchanged rows from rendering again.
const move = (from: number, to: number) => emit("move", from, to)
const remove = (index: number) => emit("remove", index)
const restore = (entry: PlaylistEntry, to: number) => emit("restore", entry, to)

function open(keys: string[]) {
  opened.value = new Set([...opened.value, ...keys])
}

function after(index: number) {
  return rows.value[index + 1]?.before ?? props.edited.length
}

// A moved track's line runs from the middle of its old row to the middle of its new one, in
// row units; the drawing stretches to the rows' height. Each end widens into the row it
// touches, so the line seems to grow out of the track.
const FLARE = 14
function curve(link: Link) {
  const from = link.from + .5
  const to = link.to + .5
  return `M${FLARE} ${from} C24 ${from} 24 ${to} ${48 - FLARE} ${to}`
}

// The widening end at the left edge; the right one is its mirror image, gradient included. Its
// tip is about as thick as the line (a row is some 41 pixels), so the two meet without a seam.
const TIP = .02
function flare(row: number) {
  const [top, bottom] = [row + .5 - TIP, row + .5 + TIP]
  return `M0 ${row} C${FLARE * .45} ${row} ${FLARE * .6} ${top} ${FLARE} ${top}`
    + `L${FLARE} ${bottom} C${FLARE * .6} ${bottom} ${FLARE * .45} ${row + 1} 0 ${row + 1}Z`
}

function linkOf(cell: Cell<PlaylistEntry>) {
  return cell.change === "moved" && cell.partner !== undefined ? props.edited[cell.partner]?.id : undefined
}

function hover(event: PointerEvent) {
  if (dragging.value === null)
    active.value = (event.target as Element).closest<HTMLElement>("[data-link]")?.dataset.link
}
</script>

<template>
  <div class="playlist-diff" :data-single="single || undefined">
    <section v-if="!narrow && !single" class="playlist-panel" aria-labelledby="upstream-title">
      <header><h2 id="upstream-title" class="section-title">{{ originalTitle }}</h2><p>{{ m.trackCount(original.length) }}</p></header>
      <ol v-if="original.length" class="track-list" @pointerover="hover" @pointerleave="active = undefined">
        <template v-for="row in rows" :key="row.key">
          <li v-if="row.fold" class="track-fold" aria-hidden="true" />
          <OriginalTrackRow v-else-if="row.left" :entry="row.left.entry" :index="row.left.index" :change="row.left.change"
            :link="linkOf(row.left)" :before="row.before" :disabled="disabled" :active="!!active && linkOf(row.left) === active"
            :title="label(row.left.entry)" :cover="cover(row.left.entry)" @restore="restore" />
          <li v-else class="track-gap" aria-hidden="true" />
        </template>
      </ol>
      <p v-else class="muted-state">{{ m.emptyUpstream }}</p>
    </section>

    <!-- Rows are one row track tall plus the hairline between them. -->
    <svg v-if="!narrow && !single" class="diff-links" :style="{ height: `calc((var(--row-track) + 1px) * ${rows.length} - 1px)` }" :viewBox="`0 0 48 ${rows.length}`" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient v-for="state in ['idle', 'active']" :id="`${gradient}-${state}`" :key="state" class="diff-flare-fill" :data-active="state === 'active' || undefined">
          <stop offset="0" class="diff-flare-row" /><stop offset="1" class="diff-flare-line" />
        </linearGradient>
      </defs>
      <g v-for="link in comparison.links" :key="link.key" :data-active="link.key === active || undefined">
        <path class="diff-flare" :d="flare(link.from)" :fill="`url(#${gradient}-${link.key === active ? 'active' : 'idle'})`" />
        <path class="diff-flare" :d="flare(link.to)" :fill="`url(#${gradient}-${link.key === active ? 'active' : 'idle'})`" transform="translate(48 0) scale(-1 1)" />
        <path class="diff-line" :d="curve(link)" vector-effect="non-scaling-stroke" />
      </g>
    </svg>

    <section class="playlist-panel" :aria-labelledby="single ? undefined : 'effective-title'" :aria-label="single ? m.sharedPlaylist : undefined">
      <header v-if="!single"><h2 id="effective-title" class="section-title">{{ m.sharedPlaylist }}</h2><p>{{ m.trackCount(edited.length) }}</p></header>
      <ol v-if="edited.length || original.length" ref="shared" class="track-list" data-testid="effective-tracks"
        :data-dragging="dragging !== null || undefined" @pointerover="hover" @pointerleave="active = undefined">
        <template v-for="(row, index) in rows" :key="row.key">
          <li v-if="row.fold" class="track-fold" :data-before="row.before" :data-after="after(index)">
            <button type="button" class="track-fold-button" @click="open(row.fold.keys)">{{ m.showUnchanged(row.fold.count) }}</button>
          </li>
          <SharedTrackRow v-else-if="row.right" :entry="row.right.entry" :index="row.right.index" :change="row.right.change"
            :partner="row.right.change === 'moved' ? row.right.partner : undefined" :before="row.before" :last="row.right.index === edited.length - 1"
            :disabled="disabled" :active="active === row.right.entry.id" :dragging="dragging === row.right.index"
            :title="label(row.right.entry)" :cover="cover(row.right.entry)" @move="move" @remove="remove" @grab="begin" />
          <OriginalTrackRow v-else-if="narrow && row.left?.change === 'removed'" ghost :entry="row.left.entry" :index="row.left.index" change="removed"
            :before="row.before" :disabled="disabled" :active="false" :title="label(row.left.entry)" :cover="cover(row.left.entry)" @restore="restore" />
          <li v-else-if="!narrow" class="track-gap" aria-hidden="true" :data-before="row.before" :data-after="row.before" />
        </template>
        <li v-if="dragging !== null" ref="dropLine" class="drop-line" aria-hidden="true" />
      </ol>
      <p v-if="!edited.length" class="muted-state">{{ m.emptyPlaylist }}</p>
      <slot />
    </section>
  </div>
</template>
