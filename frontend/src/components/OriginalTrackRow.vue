<script setup lang="ts">
import { Undo2 } from "@lucide/vue"
import TrackRow from "@/components/TrackRow.vue"
import { Button } from "@/components/ui/button"
import type { PlaylistEntry } from "@/lib/api"
import { entryLink, missingLabel } from "@/lib/format"
import { m } from "@/lib/i18n"
import type { Change } from "@/lib/playlistDiff"

// A row of the original playlist. A removed track can come back at `before`. As a `ghost` it
// stands in the shared list on a phone, without a number and marked as removed.
const props = defineProps<{
  entry: PlaylistEntry
  index: number
  change: Change
  link?: string
  before: number
  disabled: boolean
  active: boolean
  ghost?: boolean
  title: string
  cover?: string | null
}>()
const emit = defineEmits<{ restore: [entry: PlaylistEntry, to: number] }>()
</script>

<template>
  <TrackRow :position="index + 1" :title="title" :cover="cover" :to="entryLink(entry)" :data-change="change" :data-link="link"
    :data-active="active || undefined" :data-before="ghost ? before : undefined" :data-after="ghost ? before : undefined">
    <!-- An empty slot would fall back to the number. -->
    <template v-if="ghost" #index><span /></template>
    <template #meta>
      <span v-if="ghost" class="track-mark">{{ m.trackRemoved }}</span>
      <span v-else-if="change === 'removed'" class="sr-only">{{ m.trackRemoved }}</span>
      <span v-if="entry.missing && !ghost" class="track-mark" :data-missing="entry.missing">{{ missingLabel(entry.missing) }}</span>
    </template>
    <template v-if="change === 'removed'" #actions>
      <Button size="icon-sm" variant="ghost" :disabled="disabled" :aria-label="m.restoreTrack(title)" :title="m.restore"
        @click="emit('restore', props.entry, props.before)"><Undo2 aria-hidden="true" /></Button>
    </template>
  </TrackRow>
</template>
