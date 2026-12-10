<script setup lang="ts">
import { m } from "@/lib/i18n"
import { ArrowDown, ArrowLeft, ArrowUp, ImageUp, Plus, RotateCw, RotateCcw, X } from "@lucide/vue"
import { useForm } from "vee-validate"
import { computed, onMounted, onUnmounted, ref, useTemplateRef, watch } from "vue"
import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute } from "vue-router"
import ConfirmDialog from "@/components/ConfirmDialog.vue"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import LoadingState from "@/components/LoadingState.vue"
import CoverArt from "@/components/CoverArt.vue"
import ImageInput from "@/components/ImageInput.vue"
import TrackRow from "@/components/TrackRow.vue"
import { Button } from "@/components/ui/button"
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { api, ApiError, type Playlist, type PlaylistEntry } from "@/lib/api"
import { sourceName, videoId } from "@/lib/format"
import { messageOf, useWorkspace } from "@/lib/workspace"

const route = useRoute()
const { sources, jobs, status, report, fail, refresh } = useWorkspace()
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
const sourceId = computed(() => Number(route.params.id))
const source = computed(() => sources.value.find(item => item.id === sourceId.value))
const local = computed(() => source.value?.kind === "local")
// Only this playlist's own cover URL is shown, whatever the response carries.
const cover = computed(() => {
  const url = playlist.value?.cover_url
  return url && new RegExp(`^/api/sources/${sourceId.value}/cover(\\?v=\\d+)?$`).test(url) ? url : undefined
})
const picker = useTemplateRef<InstanceType<typeof ImageInput>>("picker")
const coverBusy = ref(false)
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

/** Uses `file` as the playlist's cover, or goes back to the original one without a file. */
async function changeCover(file?: File) {
  const id = sourceId.value
  coverBusy.value = true
  try {
    if (file) await api.setSourceCover(id, file)
    else await api.resetSourceCover(id)
    const fresh = await api.playlist(id)
    if (playlist.value && id === sourceId.value)
      Object.assign(playlist.value, { cover_url: fresh.cover_url, own_cover: fresh.own_cover, collage: fresh.collage })
    report(file ? m.coverSaved : m.coverReset)
    void refresh()
  } catch (problem) {
    fail(problem)
  } finally {
    coverBusy.value = false
  }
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

watch(sourceId, (id) => {
  playlist.value = undefined
  draft.value = []
  selectedAsset.value = ""
  resetForm()
  void load(id)
}, { immediate: true })

watch(() => jobs.value[0]?.completed_at, (completedAt) => {
  if (completedAt && playlist.value && !dirty.value && !saving.value && !loading.value)
    void load(sourceId.value, true)
})

function canLeave() {
  return !dirty.value || window.confirm(m.discardPlaylistChanges)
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

function move(index: number, offset: number) {
  const destination = index + offset
  if (destination < 0 || destination >= draft.value.length)
    return
  const [entry] = draft.value.splice(index, 1)
  draft.value.splice(destination, 0, entry)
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

async function confirmRemote() {
  const id = sourceId.value
  await api.acceptRemote(id)
  if (id === sourceId.value) await load(id, true)
  report(m.navidromeConfirmed)
}
</script>

<template>
  <PageHeader :title="source ? sourceName(source) : m.playlist" :description="local ? m.localPlaylistDescription : m.playlistDescription">
    <template #before><RouterLink to="/sources" class="back-link"><ArrowLeft :size="16" aria-hidden="true" /> {{ m.sources }}</RouterLink></template>
    <template v-if="playlist" #actions>
      <Button variant="ghost" size="icon" :disabled="saving || loading" :aria-label="m.refreshPlaylist" :title="m.refreshPlaylist"
        @click="refreshPlaylist"><RotateCw aria-hidden="true" /></Button>
      <Button variant="outline" class="narrow-icon" :disabled="saving || stale || !playlist.has_overlay" :title="m.resetChanges" @click="resetOpen = true"><RotateCcw aria-hidden="true" /> <span class="narrow-label">{{ m.resetChanges }}</span></Button>
      <Button :disabled="saving || stale || !dirty" @click="save">{{ saving ? m.saving : m.save }}</Button>
    </template>
  </PageHeader>
  <PageNotice v-if="pageError" tone="error">{{ pageError }}
    <template #action><Button variant="outline" size="sm" @click="load(sourceId)">{{ m.retry }}</Button></template>
  </PageNotice>
  <PageNotice v-if="stale">{{ m.playlistChanged }}</PageNotice>
  <LoadingState v-if="loading && !playlist" kind="playlist" :count="8" :label="m.playlistLoading" />
  <template v-if="playlist">
    <PageNotice v-if="playlist.suspect_count != null" :title="m.unusualYoutubeChange">
      {{ m.suspectSnapshot(playlist.suspect_count, playlist.upstream.length) }}
      <template #action><Button size="sm" variant="outline" :disabled="dirty || saving" @click="snapshotOpen = true">{{ m.confirmYoutube }}</Button></template>
    </PageNotice>
    <PageNotice v-if="playlist.remote_conflict" :title="m.reviewNavidrome">
      {{ m.navidromeUnverified }}
      <template #action><Button size="sm" variant="outline" :disabled="dirty || saving" @click="remoteOpen = true">{{ m.confirmNavidrome }}</Button></template>
    </PageNotice>
    <div class="playlist-identity">
      <button type="button" class="cover-edit" :aria-label="m.changeCover" :aria-busy="coverBusy" :disabled="coverBusy" @click="picker?.open()">
        <CoverArt :url="cover" :collage="playlist.collage" size="header" />
        <span class="cover-edit-mark" aria-hidden="true"><ImageUp :size="18" /></span>
      </button>
      <ImageInput ref="picker" @pick="changeCover" @invalid="fail" />
      <div>
        <p class="font-semibold">{{ m.sourceKindLabel(source?.kind ?? 'playlist') }}</p>
        <p class="text-muted-foreground" role="status">{{ coverBusy ? m.savingCover : dirty ? m.unsavedChanges : playlist.has_overlay ? m.savedChanges : local ? m.matchesImport : m.matchesYoutube }}</p>
        <Button v-if="playlist.own_cover" variant="link" size="sm" class="cover-reset" :disabled="coverBusy" @click="changeCover()">{{ m.resetCover }}</Button>
      </div>
    </div>

    <div class="playlist-columns">
      <section class="playlist-panel" aria-labelledby="upstream-title">
        <header><h2 id="upstream-title" class="section-title">{{ local ? m.importedOriginal : m.youtubeOriginal }}</h2><p>{{ m.trackCount(playlist.upstream.length) }}</p></header>
        <ol v-if="playlist.upstream.length" class="track-list">
          <TrackRow v-for="(entry, index) in playlist.upstream" :key="`${entry.id}-${index}`" :position="index + 1" :title="label(entry)" :cover="coverOf(entry)" />
        </ol>
        <p v-else class="muted-state">{{ m.emptyUpstream }}</p>
      </section>

      <section class="playlist-panel" aria-labelledby="effective-title">
        <header><h2 id="effective-title" class="section-title">{{ m.sharedPlaylist }}</h2><p>{{ m.trackCount(draft.length) }}</p></header>
        <ol v-if="draft.length" class="track-list" data-testid="effective-tracks">
          <TrackRow v-for="(entry, index) in draft" :key="entry.id" :position="index + 1" :title="label(entry)" :cover="coverOf(entry)">
            <template #actions>
              <Button size="icon-sm" variant="ghost" :disabled="index === 0 || saving"
                :aria-label="m.moveTrackUp(label(entry))" @click="move(index, -1)"><ArrowUp aria-hidden="true" /></Button>
              <Button size="icon-sm" variant="ghost" :disabled="index === draft.length - 1 || saving"
                :aria-label="m.moveTrackDown(label(entry))" @click="move(index, 1)"><ArrowDown aria-hidden="true" /></Button>
              <Button size="icon-sm" variant="ghost" :disabled="saving" :aria-label="m.removeNamedTrack(label(entry))"
                @click="draft.splice(index, 1)"><X aria-hidden="true" /></Button>
            </template>
          </TrackRow>
        </ol>
        <p v-else class="muted-state">{{ m.emptyPlaylist }}</p>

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
      </section>
    </div>
  </template>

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
