<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Check } from "@lucide/vue"
import { computed, nextTick, onMounted, ref, watch } from "vue"
import { useRoute, useRouter } from "vue-router"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import LoadingState from "@/components/LoadingState.vue"
import { Button } from "@/components/ui/button"
import CollapsibleSection from "@/components/CollapsibleSection.vue"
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
// A track opened from a playlist comes first in its section, which opens for it.
const route = useRoute()
const focus = typeof route.query.track === "string" ? route.query.track : undefined
if (focus) void useRouter().replace({ query: {} })
const first = (list: ReviewGroup[]) => focus ? [...list].sort((a, b) => Number(b.track_id === focus) - Number(a.track_id === focus)) : list
const holds = (list: ReviewGroup[]) => !!focus && list.some(group => group.track_id === focus)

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
onMounted(async () => {
  await load()
  await nextTick()
  document.querySelector("[data-focus]")?.scrollIntoView({ block: "start" })
})
// A sync can add suggestions while the page is open.
watch(candidates, load)

// Suggestions to decide on come first as cards; a track stays missing until one is chosen.
const toDecide = computed(() => first(groups.value.filter(group => pending(group).length)))
const noMatch = computed(() => first(groups.value.filter(group => !pending(group).length && !approvedOf(group))))
const replaced = computed(() => first(groups.value.filter(group => approvedOf(group))))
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

  <CollapsibleSection v-if="toDecide.length" :title="m.toDecide" :count="toDecide.length" storage-key="review-decide" :reveal="holds(toDecide)">
    <ul class="review-cards">
      <li v-for="group in toDecide" :key="group.track_id" class="review-card" :data-focus="group.track_id === focus || undefined">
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
  </CollapsibleSection>

  <CollapsibleSection v-if="noMatch.length" :title="m.noMatchSection" :count="noMatch.length" storage-key="review-missing" :reveal="holds(noMatch)">
    <ul class="record-list">
      <li v-for="group in noMatch" :key="group.track_id" :data-focus="group.track_id === focus || undefined">
        <ReviewEntry :group="group" :playlists="playlists(group)" :busy="busy" :searching="searching === group.track_id"
          @use="use" @undo="undo" @search="searchAgain(group)" @replaced="replacedBy" />
      </li>
    </ul>
  </CollapsibleSection>

  <CollapsibleSection v-if="replaced.length" :title="m.replacedSection" :count="replaced.length" storage-key="review-replaced" :reveal="holds(replaced)">
    <ul class="record-list">
      <li v-for="group in replaced" :key="group.track_id" :data-focus="group.track_id === focus || undefined">
        <ReviewEntry :group="group" :playlists="playlists(group)" :cover="coverOf(group)" :busy="busy" :searching="false"
          @use="use" @undo="undo" @replaced="replacedBy" />
      </li>
    </ul>
  </CollapsibleSection>
</template>
