<script setup lang="ts">
import { m } from "@/lib/i18n"
import { computed, onMounted, ref, watch } from "vue"
import ConfirmDialog from "@/components/ConfirmDialog.vue"
import FolderPicker from "@/components/FolderPicker.vue"
import LoadingState from "@/components/LoadingState.vue"
import PageNotice from "@/components/PageNotice.vue"
import SwitchSetting from "@/components/SwitchSetting.vue"
import { Skeleton } from "@/components/ui/skeleton"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { api } from "@/lib/api"
import { isActive } from "@/lib/format"
import { useOptions } from "@/lib/options"
import { messageOf, useWorkspace } from "@/lib/workspace"

// Settings → Library: where the library lives, moving it to another folder, and what a sync
// looks up and writes besides the audio.
const { status, jobs, activeJob, report, refreshJobs } = useWorkspace()
const { options, loadError: optionsError, load: loadOptions, save } = useOptions()
type Lookup = "lyrics" | "deezer" | "playlist_files"
const lookupErrors = ref<Partial<Record<Lookup, string>>>({})
async function change(key: Lookup, value: boolean) {
  lookupErrors.value = { ...lookupErrors.value, [key]: await save({ [key]: value }) }
}
const libraryPath = ref("")
const libraryLoadError = ref("")
// One field shows the current folder and takes the new one; Move is offered once they differ.
const newLibraryPath = ref("")
const libraryError = ref("")
const moveOpen = ref(false)
const libraryJob = computed(() => jobs.value.find(job => job.kind === "library"))
const libraryChanged = computed(() => !!libraryPath.value && newLibraryPath.value.trim().replace(/(.)\/+$/, "$1") !== libraryPath.value)
async function loadLibrary() {
  try {
    libraryPath.value = (await api.libraryDir()).path
    newLibraryPath.value = libraryPath.value
    libraryLoadError.value = ""
  } catch (error) { libraryLoadError.value = messageOf(error) }
}
watch(() => libraryJob.value && `${libraryJob.value.id}:${libraryJob.value.status}`, () => {
  if (libraryJob.value && !isActive(libraryJob.value))
    void loadLibrary()
})
function askMove() {
  const path = newLibraryPath.value.trim()
  if (!path.startsWith("/"))
    libraryError.value = m.absoluteFolder
  else if (path.replace(/\/+$/, "") === libraryPath.value)
    libraryError.value = m.sameLibraryFolder
  else {
    libraryError.value = ""
    moveOpen.value = true
  }
}
async function moveLibrary() {
  await api.moveLibrary(newLibraryPath.value.trim())
  report(m.libraryMoveQueued)
  await refreshJobs()
}
onMounted(loadLibrary)
</script>

<template>
  <section class="settings-section" aria-labelledby="library-title">
    <h2 id="library-title" class="section-title">{{ m.libraryFolder }}</h2>
    <p class="page-description">{{ m.libraryFolderDescription }}</p>
    <PageNotice v-if="libraryLoadError" tone="error">{{ libraryLoadError }}
      <template #action><Button variant="outline" size="sm" @click="loadLibrary">{{ m.retry }}</Button></template>
    </PageNotice>
    <LoadingState v-else-if="!libraryPath" kind="lines" :count="1" :label="m.libraryPathLoading" />
    <form v-else class="form-stack" novalidate @submit.prevent="askMove">
      <FieldGroup>
        <Field :data-invalid="libraryError ? true : undefined">
          <FieldLabel for="library-path" class="sr-only">{{ m.libraryFolder }}</FieldLabel>
          <FolderPicker id="library-path" v-model="newLibraryPath" name="library-path" :invalid="!!libraryError"
            :describedby="[libraryChanged && 'library-path-current', libraryError && 'library-path-error'].filter(Boolean).join(' ') || undefined" />
          <FieldDescription v-if="libraryChanged" id="library-path-current" class="wrap-anywhere">{{ m.currentLibraryFolder(libraryPath) }}</FieldDescription>
          <FieldError v-if="libraryError" id="library-path-error">{{ libraryError }}</FieldError>
        </Field>
      </FieldGroup>
      <div class="button-with-hint">
        <Button type="submit" variant="outline" :disabled="!libraryChanged || !!activeJob">{{ m.moveLibrary }}</Button>
        <p v-if="activeJob && libraryChanged" class="busy-hint">{{ m.waitForJob }}</p>
      </div>
    </form>
  </section>
  <section class="settings-section" aria-labelledby="lookups-title">
    <h2 id="lookups-title" class="section-title">{{ m.syncAdds }}</h2>
    <div v-if="options" class="setting-stack">
      <SwitchSetting id="lookup-lyrics" :label="m.lyricsLookup" :description="m.lyricsLookupNote" :setting="options.library.lyrics"
        :error="lookupErrors.lyrics" @change="value => change('lyrics', value)" />
      <SwitchSetting id="lookup-deezer" :label="m.deezerLookup" :description="m.deezerLookupNote" :setting="options.library.deezer"
        :error="lookupErrors.deezer" @change="value => change('deezer', value)" />
      <SwitchSetting id="playlist-files" :label="m.playlistFiles" :description="m.playlistFilesNote" :setting="options.library.playlist_files"
        :error="lookupErrors.playlist_files" @change="value => change('playlist_files', value)" />
    </div>
    <PageNotice v-else-if="optionsError" tone="error">{{ optionsError }}
      <template #action><Button variant="outline" size="sm" @click="loadOptions">{{ m.retry }}</Button></template>
    </PageNotice>
    <div v-else class="setting-stack" aria-hidden="true">
      <div v-for="index in 3" :key="index" class="setting-row">
        <div class="setting-text"><Skeleton class="skeleton-line w-40" /><Skeleton class="skeleton-meta mt-1 w-64 max-w-full" /></div>
        <Skeleton class="h-5 w-9 rounded-full" />
      </div>
    </div>
  </section>
  <ConfirmDialog v-model:open="moveOpen" :title="m.moveLibraryTitle"
    :description="m.moveLibraryDescription(newLibraryPath.trim(), status?.tracks ?? 0)"
    :confirm-text="m.moveLibrary" :confirm="moveLibrary" />
</template>
