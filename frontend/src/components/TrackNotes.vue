<script setup lang="ts">
import { useTemplateRef } from "vue"
import type { TrackNote } from "@/lib/api"
import { m } from "@/lib/i18n"
import { useFollowEnd } from "@/lib/scroll"

// What happened to each track of a step, in a short scroll box. While the step runs, the box
// keeps its newest line in view unless the owner scrolls back.
const props = defineProps<{ notes: TrackNote[]; live: boolean }>()
const box = useTemplateRef<HTMLElement>("box")
const { more, scrolled } = useFollowEnd(box, () => props.live, () => props.notes.length)
</script>

<template>
  <ol ref="box" class="track-notes" tabindex="0" :aria-label="m.trackNotes(notes.length)"
    :data-more-above="more.above || undefined" :data-more-below="more.below || undefined" @scroll.passive="scrolled">
    <li v-for="note in notes" :key="note.track_id" class="track-note" :data-outcome="note.outcome">
      <span class="track-note-dot" aria-hidden="true" />
      <span class="track-note-name">
        <span class="track-note-title">{{ note.title || note.track_id }}</span>
        <span v-if="note.artist" class="track-note-artist">{{ note.artist }}</span>
      </span>
      <span class="track-note-detail">{{ note.detail }}</span>
    </li>
  </ol>
</template>
