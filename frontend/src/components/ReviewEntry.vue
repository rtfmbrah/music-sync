<script setup lang="ts">
import { m } from "@/lib/i18n"
import { computed } from "vue"
import { Check, ChevronRight, Search } from "@lucide/vue"
import { Button } from "@/components/ui/button"
import CoverArt from "@/components/CoverArt.vue"
import ReplaceTrack from "@/components/ReplaceTrack.vue"
import type { Candidate, ReviewGroup } from "@/lib/api"
import { vUnfold } from "@/lib/unfold"
import { approvedOf, knownTitle, optionMeta, originalMeta, titleOf, youtube } from "@/lib/review"

/** A missing or replaced track as a disclosure: opened, it shows the original and every choice. */
const props = defineProps<{ group: ReviewGroup; playlists: string; cover?: string | null; busy: boolean; searching: boolean }>()
const emit = defineEmits<{ use: [candidate: Candidate]; undo: [candidate: Candidate]; search: []; replaced: [message: string] }>()

const approved = computed(() => approvedOf(props.group))
/** The replacement first, then the other suggestions, newest first. */
const choices = computed(() => [...props.group.candidates].sort((a, b) => Number(b.status === "approved") - Number(a.status === "approved")))
const title = computed(() => titleOf(props.group))
const meta = computed(() => originalMeta(props.group))
</script>

<template>
  <details v-unfold class="review-entry">
    <summary>
      <ChevronRight class="folder-chevron" :size="16" aria-hidden="true" />
      <CoverArt :url="cover" kind="track" size="row" />
      <span class="record-main">
        <strong class="record-title" :title="title">{{ title }}</strong>
        <span v-if="approved" class="record-meta" :title="approved.title">{{ m.replacedBy(approved.title) }}</span>
        <span v-else-if="meta" class="record-meta">{{ meta }}</span>
      </span>
      <span v-if="playlists" class="review-where">{{ playlists }}</span>
    </summary>
    <div class="review-detail">
      <div v-if="approved || knownTitle(group)" class="review-detail-original">
        <span v-if="approved" class="record-meta">{{ meta ? m.originalWas(meta) : m.original }}</span>
        <span v-else-if="knownTitle(group)" class="record-meta">{{ m.noMatchFound }}</span>
        <a v-if="knownTitle(group)" class="text-link review-link" :href="youtube(group.track_id)" target="_blank" rel="noopener noreferrer"
          :aria-label="m.openOriginal(title)">{{ m.originalOnYouTube }}</a>
      </div>
      <ol v-if="choices.length" class="review-options" :aria-label="m.suggestionsFor(title)">
        <li v-for="candidate in choices" :key="candidate.id" class="review-option" :data-status="candidate.status">
          <div class="record-main">
            <span class="record-title" :title="candidate.title">{{ candidate.title }}</span>
            <span v-if="candidate.status === 'approved'" class="review-match"><Check :size="14" aria-hidden="true" /> {{ m.replacement }}</span>
            <span v-else-if="optionMeta(candidate, group)" class="record-meta">{{ optionMeta(candidate, group) }}</span>
          </div>
          <div class="review-actions">
            <a class="text-link review-link" :href="youtube(candidate.track_id)" target="_blank" rel="noopener noreferrer"
              :aria-label="m.listenNamed(candidate.title)">{{ m.listen }}</a>
            <Button v-if="candidate.status === 'approved'" size="sm" variant="ghost" :disabled="busy" :aria-label="m.undoNamed(candidate.title)" @click="emit('undo', candidate)">{{ m.undoReplacement }}</Button>
            <Button v-else size="sm" variant="outline" :disabled="busy" :aria-label="m.useNamed(candidate.title)" @click="emit('use', candidate)">{{ m.useThis }}</Button>
          </div>
        </li>
      </ol>
      <div class="review-detail-foot">
        <Button v-if="!approved && knownTitle(group)" size="sm" variant="ghost" :disabled="busy"
          :aria-label="m.searchAgainNamed(title)" @click="emit('search')">
          <Search aria-hidden="true" /> {{ searching ? m.searching : m.searchAgain }}
        </Button>
        <ReplaceTrack :track-id="group.track_id" :title="title" :disabled="busy" @replaced="value => emit('replaced', value)" />
      </div>
    </div>
  </details>
</template>
