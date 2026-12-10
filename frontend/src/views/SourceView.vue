<script setup lang="ts">
import { m } from "@/lib/i18n"
import { ArrowLeft, Plus, RotateCw, RotateCcw, Trash2 } from "@lucide/vue"
import { useForm } from "vee-validate"
import { computed, onMounted, onUnmounted, ref, watch } from "vue"
import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute, useRouter } from "vue-router"
import CollapsibleSection from "@/components/CollapsibleSection.vue"
import ConfirmDialog from "@/components/ConfirmDialog.vue"
import CoverArt from "@/components/CoverArt.vue"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import LoadingState from "@/components/LoadingState.vue"
import PlaylistCover from "@/components/PlaylistCover.vue"
import PlaylistDiff from "@/components/PlaylistDiff.vue"
import SourceForm from "@/components/SourceForm.vue"
import { Button } from "@/components/ui/button"
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { api, ApiError, type Playlist, type PlaylistEntry } from "@/lib/api"
import { sourceName, videoId } from "@/lib/format"
import { messageOf, useWorkspace } from "@/lib/workspace"

const route = useRoute()
const router = useRouter()
const { sources, jobs, status, loading: sourcesLoading, report, fail, refresh } = useWorkspace()
const playlist = ref<Playlist>()
type DraftEntry = PlaylistEntry & { existing: boolean }
const draft = ref<DraftEntry[]>([])
const pageError = ref("")
const saving = ref(false)
const loading = ref(true)
const stale = ref(false)
const resetOpen = ref(false)
const reloadOpen = ref(false)
const snapshotOpen = ref(false)
const remoteOpen = ref(false)
const removeOpen = ref(false)
let removed = false
const sourceId = computed(() => Number(route.params.id))
const source = computed(() => sources.value.find(item => item.id === sourceId.value))
const local = computed(() => source.value?.kind === "local")
// A single track has no playlist to edit; its page holds the settings alone.
const single = computed(() => source.value?.kind === "track")
const coverBusy = ref(false)
const coverNote = computed(() => coverBusy.value ? m.savingCover
  : playlist.value?.own_cover ? m.coverOwn : playlist.value?.youtube_cover ? m.coverYoutube : m.coverCollage)
const playlistState = computed(() => dirty.value ? m.unsavedChanges : playlist.value?.has_overlay ? m.savedChanges : local.value ? m.matchesImport : m.matchesYoutube)
const titles = computed(() => new Map((status.value?.assets ?? []).map(asset => [asset.track_id ?? asset.id, asset.title])))
const covers = computed(() => new Map((status.value?.assets ?? []).map(asset => [asset.track_id ?? asset.id, asset.cover_url])))
const dirty = computed(() => playlist.value !== undefined && (
  draft.value.length !== playlist.value.effective.length
  || draft.value.some((entry, index) => entry.id !== playlist.value?.effective[index]?.id)))
let loadRevision = 0
let newEntry = 0

const { defineField, errors, handleSubmit, resetForm } = useForm({
  initialValues: { reference: "" },
  validationSchema: { reference: (value: string) => !!videoId(value) || m.validTrackLink },
})
const [reference, inputAttributes] = defineField("reference")
const selectedAsset = ref("")

function showPlaylist(value: Playlist) {
  playlist.value = value
  draft.value = value.effective.map(entry => ({ ...entry, existing: true }))
  stale.value = false
}

async function load(id: number, preserveDraft = false) {
  const attempt = ++loadRevision
  loading.value = true
  pageError.value = ""
  try {
    if (!Number.isSafeInteger(id) || id < 1)
      throw new Error(m.invalidPlaylistId)
    const value = await api.playlist(id)
    if (attempt === loadRevision && (!preserveDraft || !dirty.value)) {
      showPlaylist(value)
    }
  } catch (problem) {
    if (attempt === loadRevision)
      pageError.value = messageOf(problem)
  } finally {
    if (attempt === loadRevision)
      loading.value = false
  }
}

// The page waits for the source list to know whether there is a playlist to load, and loads
// again only for another source or when a playlist became a single track or back.
const shown = computed(() => sourcesLoading.value || !source.value ? undefined : `${sourceId.value}:${single.value ? "track" : "list"}`)
watch(shown, (key, previous) => {
  if (!key) loading.value = sourcesLoading.value
  if (!key || key === previous) return
  playlist.value = undefined
  draft.value = []
  selectedAsset.value = ""
  resetForm()
  if (single.value) loading.value = false
  else void load(sourceId.value)
}, { immediate: true })

watch(() => jobs.value[0]?.completed_at, (completedAt) => {
  if (completedAt && playlist.value && !dirty.value && !saving.value && !loading.value)
    void load(sourceId.value, true)
})

function canLeave() {
  return removed || !dirty.value || window.confirm(m.discardPlaylistChanges)
}

function beforeUnload(event: BeforeUnloadEvent) {
  if (dirty.value) {
    event.preventDefault()
    event.returnValue = true
  }
}

onMounted(() => window.addEventListener("beforeunload", beforeUnload))
onUnmounted(() => { ++loadRevision; window.removeEventListener("beforeunload", beforeUnload) })
onBeforeRouteLeave(canLeave)
onBeforeRouteUpdate(canLeave)

function label(entry: PlaylistEntry) {
  return entry.title || titles.value.get(entry.track_id) || entry.track_id
}

// Tracks added in the editor carry no cover yet; the library knows theirs.
function coverOf(entry: PlaylistEntry) {
  return entry.cover_url ?? covers.value.get(entry.track_id)
}

// `to` is the place in the list before the track is taken out, as a drop target names it.
function move(from: number, to: number) {
  if (to < 0 || to > draft.value.length || to === from || to === from + 1)
    return
  const [entry] = draft.value.splice(from, 1)
  draft.value.splice(to > from ? to - 1 : to, 0, entry)
}

// A removed track comes back where it stood. Saved removals have no occurrence left to reuse,
// so the track returns as a new one; the comparison still lines it up with the original.
function restore(entry: PlaylistEntry, to: number) {
  const saved = playlist.value?.effective.some(item => item.id === entry.id)
    && !draft.value.some(item => item.id === entry.id)
  draft.value.splice(to, 0, saved ? { ...entry, existing: true } : { ...entry, id: `draft-${++newEntry}`, existing: false })
}

function addEntry(trackId: string) {
  draft.value.push({ track_id: trackId, id: `draft-${++newEntry}`, existing: false })
}

const addReference = handleSubmit(({ reference: input }) => {
  const id = videoId(input)
  if (id) {
    addEntry(id)
    resetForm()
  }
})

function addAsset() {
  if (selectedAsset.value) {
    addEntry(selectedAsset.value)
    selectedAsset.value = ""
  }
}

async function save() {
  const revision = playlist.value?.revision
  if (revision === undefined || stale.value || saving.value)
    return
  saving.value = true
  const id = sourceId.value
  try {
    const entries = draft.value.map(({ existing, id, track_id }) => existing ? { id, track_id } : { track_id })
    const result = await api.savePlaylist(id, revision, entries)
    if (id !== sourceId.value)
      return
    result ? showPlaylist(result) : await load(id)
    report(m.playlistChangesSaved)
  } catch (problem) {
    if (problem instanceof ApiError && problem.status === 409)
      stale.value = true
    else
      fail(problem)
  } finally {
    saving.value = false
  }
}

async function reset() {
  const id = sourceId.value
  const revision = playlist.value?.revision
  if (revision === undefined)
    return
  const result = await api.resetPlaylist(id, revision)
  if (id !== sourceId.value) return
  result ? showPlaylist(result) : await load(id)
  report(m.playlistReset)
}

function refreshPlaylist() {
  if (dirty.value) reloadOpen.value = true
  else void load(sourceId.value)
}

async function confirmSnapshot() {
  const id = sourceId.value
  const revision = playlist.value?.revision
  if (!revision) return
  await api.acceptSnapshot(id, revision)
  if (id === sourceId.value) await load(id, true)
  report(m.youtubeConfirmed)
}

async function removeSource() {
  await api.removeSource(sourceId.value)
  removed = true
  report(m.sourceRemoved)
  await refresh()
  await router.push("/sources")
}

// A new link may name another playlist, so the comparison is loaded again.
async function sourceSaved() {
  report(m.sourceSaved)
  await refresh()
  if (!single.value && !dirty.value) await load(sourceId.value, true)
}

async function confirmRemote() {
  const id = sourceId.value
  await api.acceptRemote(id)
  if (id === sourceId.value) await load(id, true)
  report(m.navidromeConfirmed)
}
</script>

<template>
  <PageHeader :title="source ? sourceName(source) : m.source" :description="single ? undefined : local ? m.localPlaylistDescription : m.playlistDescription">
    <template #before><RouterLink to="/sources" class="back-link"><ArrowLeft :size="16" aria-hidden="true" /> {{ m.sources }}</RouterLink></template>
  </PageHeader>
  <PageNotice v-if="pageError" tone="error">{{ pageError }}
    <template #action><Button variant="outline" size="sm" @click="load(sourceId)">{{ m.retry }}</Button></template>
  </PageNotice>
  <PageNotice v-if="!sourcesLoading && !source" tone="error">{{ m.sourceNotFound }}</PageNotice>
  <PageNotice v-if="stale">{{ m.playlistChanged }}</PageNotice>
  <LoadingState v-if="(loading && !playlist) || sourcesLoading" kind="playlist" :count="8" :label="m.playlistLoading" />

  <section v-if="source && (playlist || single)" class="source-overview" aria-labelledby="source-settings-title">
    <h2 id="source-settings-title" class="sr-only">{{ m.sourceSettings }}</h2>
    <figure class="source-cover">
      <PlaylistCover v-if="playlist" v-model:busy="coverBusy" :source-id="sourceId" :cover="playlist" size="large" @changed="cover => Object.assign(playlist!, cover)" />
      <CoverArt v-else :url="source.cover_url" kind="track" size="large" />
      <figcaption v-if="playlist" class="source-cover-note" role="status">{{ coverNote }}</figcaption>
    </figure>
    <SourceForm v-if="!local" :source="source" @saved="sourceSaved">
      <Button type="button" variant="outline" class="source-remove" @click="removeOpen = true"><Trash2 aria-hidden="true" /> {{ m.removeSource }}</Button>
    </SourceForm>
    <div v-else class="source-form">
      <p class="font-semibold">{{ m.sourceKindLabel(source.kind) }}</p>
      <div class="source-form-actions">
        <Button type="button" variant="outline" class="source-remove" @click="removeOpen = true"><Trash2 aria-hidden="true" /> {{ m.removeSource }}</Button>
      </div>
    </div>
  </section>

  <template v-if="playlist">
    <PageNotice v-if="playlist.suspect_count != null" :title="m.unusualYoutubeChange">
      {{ m.suspectSnapshot(playlist.suspect_count, playlist.upstream.length) }}
      <template #action><Button size="sm" variant="outline" :disabled="dirty || saving" @click="snapshotOpen = true">{{ m.confirmYoutube }}</Button></template>
    </PageNotice>
    <PageNotice v-if="playlist.remote_conflict" :title="m.reviewNavidrome">
      {{ m.navidromeUnverified }}
      <template #action><Button size="sm" variant="outline" :disabled="dirty || saving" @click="remoteOpen = true">{{ m.confirmNavidrome }}</Button></template>
    </PageNotice>

    <CollapsibleSection :title="m.tracks" :count="draft.length" storage-key="source-tracks" :initially-open="false" lazy>
      <template #actions>
        <p class="section-state" role="status">{{ playlistState }}</p>
        <Button variant="ghost" size="icon" :disabled="saving || loading" :aria-label="m.refreshPlaylist" :title="m.refreshPlaylist"
          @click="refreshPlaylist"><RotateCw aria-hidden="true" /></Button>
        <Button variant="outline" class="narrow-icon" :disabled="saving || stale || !playlist.has_overlay" :title="m.resetChanges" @click="resetOpen = true"><RotateCcw aria-hidden="true" /> <span class="narrow-label">{{ m.resetChanges }}</span></Button>
        <Button :disabled="saving || stale || !dirty" @click="save">{{ saving ? m.saving : m.savePlaylist }}</Button>
      </template>
      <PlaylistDiff :original="playlist.upstream" :edited="draft" :original-title="local ? m.importedOriginal : m.youtubeOriginal"
        :disabled="saving" :label="label" :cover="coverOf" @move="move" @remove="index => draft.splice(index, 1)" @restore="restore">
        <div class="playlist-add">
          <form v-if="status?.assets.length" novalidate @submit.prevent="addAsset">
            <FieldGroup>
              <Field>
                <FieldLabel for="playlist-asset">{{ m.trackFromLibrary }}</FieldLabel>
                <div class="form-row">
                  <select id="playlist-asset" v-model="selectedAsset" name="library-track" class="select" :disabled="saving">
                    <option value="">{{ m.selectTrack }}</option>
                    <option v-for="asset in status.assets" :key="asset.id" :value="asset.track_id ?? asset.id">{{ asset.title }}<template v-if="asset.artist">, {{ asset.artist }}</template></option>
                  </select>
                  <Button type="submit" variant="outline" :disabled="!selectedAsset || saving"><Plus aria-hidden="true" /> {{ m.add }}</Button>
                </div>
              </Field>
            </FieldGroup>
          </form>
          <form novalidate @submit="addReference">
            <FieldGroup>
              <Field :data-invalid="errors.reference ? true : undefined">
                <FieldLabel for="playlist-track">{{ m.youtubeTrack }}</FieldLabel>
                <div class="form-row">
                  <Input id="playlist-track" v-model="reference" v-bind="inputAttributes" autocomplete="off" name="youtube-track"
                    :placeholder="m.youtubeTrackPlaceholder" :disabled="saving" :spellcheck="false"
                    :aria-invalid="!!errors.reference" :aria-describedby="errors.reference ? 'playlist-track-error' : undefined" />
                  <Button type="submit" variant="outline" :disabled="saving"><Plus aria-hidden="true" /> {{ m.add }}</Button>
                </div>
                <FieldError v-if="errors.reference" id="playlist-track-error">{{ errors.reference }}</FieldError>
              </Field>
            </FieldGroup>
          </form>
        </div>
      </PlaylistDiff>
    </CollapsibleSection>
  </template>

  <ConfirmDialog v-model:open="removeOpen" :title="m.removeSourceTitle(source ? sourceName(source) : m.source)"
    :description="m.removeSourceDescription"
    :confirm-text="m.removeSource" :confirm="removeSource" />
  <ConfirmDialog v-model:open="resetOpen" :title="m.resetChangesTitle"
    :description="m.resetChangesDescription"
    :confirm-text="m.reset" :confirm="reset" />
  <ConfirmDialog v-model:open="reloadOpen" :title="m.reloadTitle"
    :description="m.reloadDescription"
    :confirm-text="m.discardAndReload" :confirm="() => load(sourceId)" />
  <ConfirmDialog v-model:open="snapshotOpen" :title="m.confirmYoutubeTitle"
    :description="m.confirmYoutubeDescription"
    :confirm-text="m.confirmState" :confirm="confirmSnapshot" />
  <ConfirmDialog v-model:open="remoteOpen" :title="m.confirmNavidromeTitle"
    :description="m.confirmNavidromeDescription"
    :confirm-text="m.confirmState" :confirm="confirmRemote" />
</template>
