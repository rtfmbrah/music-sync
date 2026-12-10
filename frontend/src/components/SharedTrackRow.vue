<script setup lang="ts">
import { ArrowDown, ArrowUp, GripVertical, X } from "@lucide/vue"
import TrackRow from "@/components/TrackRow.vue"
import { Button } from "@/components/ui/button"
import type { PlaylistEntry } from "@/lib/api"
import { entryLink, missingLabel } from "@/lib/format"
import { m } from "@/lib/i18n"
import type { Change } from "@/lib/playlistDiff"

// A row of the shared playlist. Its number is the drag handle. Props are plain values so that
// a long list renders again only the rows whose content changed.
const props = defineProps<{
  entry: PlaylistEntry
  index: number
  change: Change
  partner?: number
  before: number
  last: boolean
  disabled: boolean
  active: boolean
  dragging: boolean
  title: string
  cover?: string | null
}>()
const emit = defineEmits<{ move: [from: number, to: number]; remove: [index: number]; grab: [event: PointerEvent, index: number] }>()

function grab(event: PointerEvent) {
  if (!props.disabled) emit("grab", event, props.index)
}
</script>

<template>
  <TrackRow :position="index + 1" :title="title" :cover="cover" :to="entryLink(entry)" :data-change="change" :data-link="change === 'moved' ? entry.id : undefined"
    :data-active="active || undefined" :data-dragging="dragging || undefined" :data-before="before" :data-after="before + 1">
    <template #index>
      <span class="track-grip" :data-disabled="disabled || undefined" @pointerdown="grab">
        <GripVertical class="track-grip-icon" /><span>{{ index + 1 }}</span>
      </span>
    </template>
    <template #meta>
      <span v-if="change === 'added'" class="sr-only">{{ m.trackAdded }}</span>
      <span v-if="partner !== undefined" class="track-mark">{{ m.movedFrom(partner + 1) }}</span>
      <span v-if="entry.missing" class="track-mark" :data-missing="entry.missing">{{ missingLabel(entry.missing) }}</span>
    </template>
    <template #actions>
      <Button size="icon-sm" variant="ghost" :disabled="index === 0 || disabled"
        :aria-label="m.moveTrackUp(title)" @click="emit('move', index, index - 1)"><ArrowUp aria-hidden="true" /></Button>
      <Button size="icon-sm" variant="ghost" :disabled="last || disabled"
        :aria-label="m.moveTrackDown(title)" @click="emit('move', index, index + 2)"><ArrowDown aria-hidden="true" /></Button>
      <Button size="icon-sm" variant="ghost" :disabled="disabled" :aria-label="m.removeNamedTrack(title)"
        @click="emit('remove', index)"><X aria-hidden="true" /></Button>
    </template>
  </TrackRow>
</template>
