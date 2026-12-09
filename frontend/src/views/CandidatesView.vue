<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Check } from "@lucide/vue"
import { computed, onMounted, ref, watch } from "vue"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import LoadingState from "@/components/LoadingState.vue"
import { Button } from "@/components/ui/button"
import CoverArt from "@/components/CoverArt.vue"
import EmptyState from "@/components/EmptyState.vue"
import ReplaceTrack from "@/components/ReplaceTrack.vue"
import ReviewEntry from "@/components/ReviewEntry.vue"
import { api, type Candidate, type ReviewGroup } from "@/lib/api"
import { approvedOf, knownTitle, optionMeta, originalMeta, pending, playlistsOf, sameAudio, titleOf, youtube } from "@/lib/review"
import { messageOf, useWorkspace } from "@/lib/workspace"

const { candidates, sources, status, error, report, fail, refresh } = useWorkspace()
const groups = ref<ReviewGroup[]>([])
const loaded = ref(false)
const busy = ref(false)
/** The track whose search is running, so only its button says so. */
const searching = ref<string | null>(null)
const loadError = ref("")

async function load() {
  try {
    groups.value = await api.review()
    loadError.value = ""
  } catch (problem) {
    loadError.value = messageOf(problem)
  } finally {
    loaded.value = true
  }
}
onMounted(load)
// A sync can add suggestions while the page is open.
watch(candidates, load)

// Suggestions to decide on come first as cards; a track stays missing until one is chosen.
const toDecide = computed(() => groups.value.filter(group => pending(group).length))
const noMatch = computed(() => groups.value.filter(group => !pending(group).length && !approvedOf(group)))
const replaced = computed(() => groups.value.filter(group => approvedOf(group)))
const summary = computed(() => groups.value.length ? m.reviewSummary(toDecide.value.length, noMatch.value.length, replaced.value.length) : "")
const playlists = (group: ReviewGroup) => playlistsOf(group, sources.value)
/** The replacement's cover from the library, once it was downloaded. */
const coverOf = (group: ReviewGroup) => {
  const chosen = approvedOf(group)
  return chosen ? status.value?.assets.find(asset => asset.id === chosen.track_id)?.cover_url ?? null : null
}

async function act(work: () => Promise<unknown>, done: string | (() => string)) {
  busy.value = true
  try {
    await work()
    report(typeof done === "string" ? done : done())
    await refresh()
    await load()
  } catch (problem) {
    fail(problem)
  } finally {
    busy.value = false
  }
}
const use = (candidate: Candidate) => act(() => api.decideCandidate(candidate.id, "approve"), m.candidateApproved)
const undo = (candidate: Candidate) => act(() => api.decideCandidate(candidate.id, "dismiss"), m.replacementUndone)
const dismissAll = (group: ReviewGroup) => act(async () => {
  for (const candidate of pending(group)) await api.decideCandidate(candidate.id, "dismiss")
}, m.suggestionsDismissed)
async function searchAgain(group: ReviewGroup) {
  let found = 0
  searching.value = group.track_id
  await act(async () => { found = (await api.searchReplacements(group.track_id)).found }, () => m.searchFound(found))
  searching.value = null
}
async function replacedBy(message: string) {
  report(message)
  await refresh()
  await load()
}
</script>

<template>
  <PageHeader :title="m.review"><p v-if="summary" class="source-summary">{{ summary }}</p></PageHeader>
  <PageNotice v-if="loadError" tone="error">{{ loadError }}
    <template #action><Button variant="outline" size="sm" @click="load">{{ m.retry }}</Button></template>
  </PageNotice>
  <LoadingState v-if="!loaded" :count="4" :label="m.reviewLoading" />
  <EmptyState v-else-if="!groups.length && !error && !loadError" :title="m.noSuggestions" />

  <section v-if="toDecide.length" class="activity-section" aria-labelledby="decide-title">
    <h2 id="decide-title" class="section-title">{{ m.toDecide }}</h2>
    <ul class="review-cards">
      <li v-for="group in toDecide" :key="group.track_id" class="review-card">
        <div class="review-original">
          <CoverArt kind="track" size="row" />
          <div class="record-main">
            <strong class="record-title" :title="titleOf(group)">{{ titleOf(group) }}</strong>
            <span v-if="originalMeta(group)" class="record-meta">{{ originalMeta(group) }}</span>
            <span v-if="playlists(group)" class="record-meta">{{ playlists(group) }}</span>
          </div>
          <a v-if="knownTitle(group)" class="text-link review-link" :href="youtube(group.track_id)" target="_blank" rel="noopener noreferrer"
            :aria-label="m.openOriginal(titleOf(group))">{{ m.originalOnYouTube }}</a>
        </div>
        <ol class="review-options" :aria-label="m.pendingSuggestions(pending(group).length)">
          <li v-for="candidate in pending(group)" :key="candidate.id" class="review-option">
            <div class="record-main">
              <span class="record-title" :title="candidate.title">{{ candidate.title }}</span>
              <span v-if="optionMeta(candidate, group)" class="record-meta">{{ optionMeta(candidate, group) }}</span>
              <span v-if="sameAudio(candidate)" class="review-match"><Check :size="14" aria-hidden="true" /> {{ m.sameAudio }}</span>
            </div>
            <div class="review-actions">
              <a class="text-link review-link" :href="youtube(candidate.track_id)" target="_blank" rel="noopener noreferrer"
                :aria-label="m.listenNamed(candidate.title)">{{ m.listen }}</a>
              <Button size="sm" :variant="sameAudio(candidate) ? 'default' : 'outline'" :disabled="busy"
                :aria-label="m.useNamed(candidate.title)" @click="use(candidate)">{{ m.useThis }}</Button>
            </div>
          </li>
        </ol>
        <div class="review-foot">
          <ReplaceTrack :track-id="group.track_id" :title="titleOf(group)" :disabled="busy" @replaced="replacedBy" />
          <Button class="review-foot-end" size="sm" variant="ghost" :disabled="busy"
            :aria-label="m.noneOfTheseNamed(titleOf(group))" @click="dismissAll(group)">{{ m.noneOfThese }}</Button>
        </div>
      </li>
    </ul>
  </section>

  <section v-if="noMatch.length" class="activity-section" aria-labelledby="missing-title">
    <h2 id="missing-title" class="section-title">{{ m.noMatchSection }}</h2>
    <ul class="record-list">
      <li v-for="group in noMatch" :key="group.track_id">
        <ReviewEntry :group="group" :playlists="playlists(group)" :busy="busy" :searching="searching === group.track_id"
          @use="use" @undo="undo" @search="searchAgain(group)" @replaced="replacedBy" />
      </li>
    </ul>
  </section>

  <section v-if="replaced.length" class="activity-section" aria-labelledby="replaced-title">
    <h2 id="replaced-title" class="section-title">{{ m.replacedSection }}</h2>
    <ul class="record-list">
      <li v-for="group in replaced" :key="group.track_id">
        <ReviewEntry :group="group" :playlists="playlists(group)" :cover="coverOf(group)" :busy="busy" :searching="false"
          @use="use" @undo="undo" @replaced="replacedBy" />
      </li>
    </ul>
  </section>
</template>
