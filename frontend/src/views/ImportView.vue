<script setup lang="ts">
import { m } from "@/lib/i18n"
import { FolderInput } from "@lucide/vue"
import { computed, onMounted, ref, watch } from "vue"
import EmptyState from "@/components/EmptyState.vue"
import FolderPicker from "@/components/FolderPicker.vue"
import JobDetails from "@/components/JobDetails.vue"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { api, type ImportReport } from "@/lib/api"
import { isActive, jobTitle, number } from "@/lib/format"
import { messageOf, useWorkspace } from "@/lib/workspace"

const { jobs, sources, activeJob, refreshJobs, report } = useWorkspace()
const folder = ref("")
const formError = ref("")
const loadError = ref("")
const starting = ref(false)
const result = ref<ImportReport | null>()
const importJob = computed(() => jobs.value.find(job => job.kind === "import"))
const busy = computed(() => starting.value || !!activeJob.value)

async function load() {
  try {
    result.value = await api.importReport()
    loadError.value = ""
    if (!folder.value && result.value)
      folder.value = result.value.folder
  } catch (problem) {
    loadError.value = messageOf(problem)
  }
}

onMounted(load)
watch(() => importJob.value && `${importJob.value.id}:${importJob.value.status}`, () => {
  if (importJob.value && !isActive(importJob.value))
    void load()
})

async function start(dryRun: boolean) {
  const path = folder.value.trim()
  if (!path.startsWith("/")) {
    formError.value = m.importFolderAbsolute
    return
  }
  starting.value = true
  formError.value = ""
  try {
    await api.startImport(path, dryRun)
    report(dryRun ? m.importPlanQueued : m.importQueued)
    await refreshJobs()
  } catch (problem) {
    formError.value = messageOf(problem)
  } finally {
    starting.value = false
  }
}

const counts = computed(() => result.value ? [
  [m.audioFiles, result.value.audio_files],
  [m.recordings, result.value.recordings],
  [result.value.dry_run ? m.toImport : m.imported, result.value.imported],
  [m.alreadyInLibrary, result.value.already_in_library],
  [m.sameAudioOtherVideo, result.value.same_audio ?? 0],
  [m.duplicates, result.value.duplicates],
  [m.withoutId, result.value.without_id],
  [m.metadataRefresh, result.value.metadata_refresh],
] as const : [])
</script>

<template>
  <PageHeader :title="m.import" />

  <form class="import-form" novalidate @submit.prevent="start(false)">
    <FieldGroup>
      <Field :data-invalid="formError ? true : undefined">
        <FieldLabel for="import-folder">{{ m.importFolder }}</FieldLabel>
        <FolderPicker id="import-folder" v-model="folder" name="import-folder" :invalid="!!formError"
          :describedby="formError ? 'import-folder-hint import-folder-error' : 'import-folder-hint'" />
        <FieldDescription id="import-folder-hint">{{ m.importFolderHint }}</FieldDescription>
        <FieldError v-if="formError" id="import-folder-error">{{ formError }}</FieldError>
      </Field>
    </FieldGroup>
    <div class="page-actions button-with-hint">
      <Button type="button" variant="outline" :disabled="busy" @click="start(true)">{{ m.previewImport }}</Button>
      <Button type="submit" :disabled="busy"><FolderInput aria-hidden="true" /> {{ m.startImport }}</Button>
      <p v-if="activeJob" class="busy-hint">{{ m.waitForJob }}</p>
    </div>
  </form>

  <section v-if="importJob && isActive(importJob)" class="section" aria-labelledby="import-job-title">
    <h2 id="import-job-title" class="section-title">{{ m.running }}</h2>
    <div class="record-list"><JobDetails :job="importJob" :title="jobTitle(importJob, sources)" /></div>
  </section>

  <PageNotice v-if="loadError" tone="error">{{ loadError }}
    <template #action><Button variant="outline" size="sm" @click="load">{{ m.retry }}</Button></template>
  </PageNotice>
  <section v-if="result" class="section import-report" aria-labelledby="import-report-title">
    <h2 id="import-report-title" class="section-title">{{ result.dry_run ? m.latestImportPlan : m.latestImport }}</h2>
    <p class="page-description wrap-anywhere">{{ m.importFrom(result.folder) }}</p>
    <dl class="settings-list" :aria-label="m.importDetails">
      <div v-for="[label, value] in counts" :key="label"><dt>{{ label }}</dt><dd>{{ number(value) }}</dd></div>
    </dl>

    <section v-if="result.playlists.length" class="section" aria-labelledby="import-playlists-title">
      <h3 id="import-playlists-title" class="section-title">{{ m.importedPlaylists }}</h3>
      <ul class="record-list">
        <li v-for="playlist in result.playlists" :key="playlist.name" class="source-row">
          <div class="record-main">
            <strong class="record-title">{{ playlist.name }}</strong>
            <span class="record-meta">{{ m.playlistMatches(playlist.matched, playlist.entries, playlist.missing) }}</span>
            <span class="record-meta">{{ playlist.action }}</span>
          </div>
        </li>
      </ul>
    </section>

    <details v-if="result.problems.length" class="import-problems">
      <summary>{{ m.importProblems(result.problems.length) }}</summary>
      <ul>
        <li v-for="(problem, index) in result.problems" :key="index">
          <code class="wrap-anywhere">{{ problem.path }}</code>
          <span>{{ problem.reason }}</span>
        </li>
      </ul>
    </details>
  </section>
  <EmptyState v-else-if="result === null" :title="m.noImport" />
</template>
