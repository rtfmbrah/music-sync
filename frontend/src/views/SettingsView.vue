<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Check, Copy, RotateCw, TriangleAlert } from "@lucide/vue"
import AppearanceSettings from "@/components/AppearanceSettings.vue"
import CookieImport from "@/components/CookieImport.vue"
import FolderPicker from "@/components/FolderPicker.vue"
import { computed, onMounted, onUnmounted, ref, watch } from "vue"
import { api, ApiError, type Schedule } from "@/lib/api"
import { formatDate, isActive } from "@/lib/format"
import { messageOf } from "@/lib/workspace"
import ConfirmDialog from "@/components/ConfirmDialog.vue"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import LoadingState from "@/components/LoadingState.vue"
import SyncLog from "@/components/SyncLog.vue"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { useWorkspace } from "@/lib/workspace"

const { status, loading, jobs, activeJob, refresh, refreshJobs, report, fail } = useWorkspace()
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
const checking = ref(false)
const scheduleData = ref<Schedule>()
const enabled = ref(false)
const amount = ref<number | string>(1)
const unit = ref(3600)
const timing = ref<"interval" | "cron">("interval")
const cron = ref("")
const scheduleError = ref("")
const scheduleLoadError = ref("")
let scheduleRevision = 0
const scheduleSaving = ref(false)
const intervalEdited = ref(false)
const scheduleEdited = ref(false)
let schedulePoll: ReturnType<typeof setInterval> | undefined
function applySchedule(value: Schedule) {
  scheduleData.value = value
  intervalEdited.value = false
  scheduleEdited.value = false
  enabled.value = value.enabled
  timing.value = value.cron ? "cron" : "interval"
  cron.value = value.cron ?? ""
  unit.value = value.interval_seconds % 86400 === 0 ? 86400 : value.interval_seconds % 3600 === 0 ? 3600 : 60
  amount.value = value.interval_seconds / unit.value
}
async function loadSchedule() {
  if (scheduleSaving.value) return
  const revision = ++scheduleRevision
  try {
    const value = await api.schedule()
    if (revision !== scheduleRevision) return
    if (scheduleEdited.value) scheduleData.value = value
    else applySchedule(value)
    scheduleLoadError.value = ""
  }
  catch (error) { if (revision === scheduleRevision) scheduleLoadError.value = messageOf(error) }
}
async function saveSchedule() {
  const byCron = timing.value === "cron"
  const seconds = intervalEdited.value && !byCron ? Number(amount.value) * Number(unit.value) : scheduleData.value!.interval_seconds
  if (byCron ? !cron.value.trim() : (intervalEdited.value && !Number.isInteger(Number(amount.value))) || seconds < 60 || seconds > 30 * 86400) {
    scheduleError.value = byCron ? m.cronInvalid : m.scheduleInvalid
    return
  }
  ++scheduleRevision
  scheduleSaving.value = true
  scheduleError.value = ""
  try { applySchedule(await api.saveSchedule(enabled.value, seconds, byCron ? cron.value.trim() : null)); report(m.scheduleSaved) }
  catch (error) {
    // The server reads the expression; a refusal belongs next to the field.
    if (byCron && error instanceof ApiError && error.status === 400) scheduleError.value = m.cronInvalid
    else fail(error)
  }
  finally { scheduleSaving.value = false }
}
onMounted(() => { void loadSchedule(); void loadLibrary(); schedulePoll = setInterval(loadSchedule, 30_000) })
onUnmounted(() => clearInterval(schedulePoll))

async function check() {
  checking.value = true
  try { await refresh() } finally { checking.value = false }
}

async function cookiesSaved() {
  report(m.cookiesSaved)
  await refresh()
}

async function copy(value: string, success: string, unavailable: string) {
  try {
    await navigator.clipboard.writeText(value)
    report(success)
  } catch {
    fail(unavailable)
  }
}
</script>

<template>
  <PageHeader :title="m.settings" class="settings-header">
    <template #actions><Button variant="outline" :disabled="checking" @click="check"><RotateCw aria-hidden="true" /> {{ checking ? m.checking : m.refreshStatus }}</Button></template>
  </PageHeader>
  <section v-if="loading || status" class="settings-section" aria-labelledby="connection-title">
    <h2 id="connection-title" class="section-title">{{ m.connections }}</h2>
    <LoadingState v-if="loading" kind="lines" :count="2" :label="m.settingsLoading" />
    <dl v-else-if="status" class="settings-list">
      <div>
        <dt>{{ m.youtubeCookies }}</dt>
        <dd v-if="status.settings.cookies_configured && status.settings.cookies_rejected_at" data-problem>
          <TriangleAlert :size="17" aria-hidden="true" />{{ m.cookiesRejected(formatDate(status.settings.cookies_rejected_at)) }}</dd>
        <dd v-else><Check v-if="status.settings.cookies_configured" :size="17" aria-hidden="true" />{{ status.settings.cookies_configured ? m.configured : m.notConfigured }}</dd>
      </div>
      <div>
        <dt>Navidrome</dt>
        <dd><Check v-if="status.settings.navidrome_configured" :size="17" aria-hidden="true" />{{ status.settings.navidrome_configured ? m.configured : m.notConfigured }}</dd>
      </div>
    </dl>
  </section>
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
  <ConfirmDialog v-model:open="moveOpen" :title="m.moveLibraryTitle"
    :description="m.moveLibraryDescription(newLibraryPath.trim(), status?.tracks ?? 0)"
    :confirm-text="m.moveLibrary" :confirm="moveLibrary" />
  <section id="cookies" class="settings-section" aria-labelledby="cookies-title">
    <h2 id="cookies-title" class="section-title">{{ m.importCookies }}</h2>
    <p class="page-description">{{ m.importCookiesDescription }}</p>
    <CookieImport :configured="!!status?.settings.cookies_configured" @saved="cookiesSaved" />
  </section>
  <section class="settings-section" aria-labelledby="schedule-title">
    <h2 id="schedule-title" class="section-title">{{ m.automaticSync }}</h2>
    <form v-if="scheduleData" class="form-stack" @submit.prevent="saveSchedule">
      <label class="checkbox-label"><input v-model="enabled" type="checkbox" name="schedule-enabled" @change="scheduleEdited = true" /> {{ m.enableAutomaticSync }}</label>
      <ToggleGroup v-model="timing" variant="outline" type="single" :aria-label="m.scheduleTiming" class="w-fit"
        @update:model-value="value => { if (!value) timing = 'interval'; scheduleError = ''; scheduleEdited = true }">
        <ToggleGroupItem value="interval">{{ m.scheduleInterval }}</ToggleGroupItem>
        <ToggleGroupItem value="cron">{{ m.scheduleCron }}</ToggleGroupItem>
      </ToggleGroup>
      <Field v-if="timing === 'cron'" :data-invalid="scheduleError ? true : undefined">
        <FieldLabel for="schedule-cron">{{ m.cronExpression }}</FieldLabel>
        <Input id="schedule-cron" v-model="cron" class="cron-input" name="schedule-cron" autocomplete="off" spellcheck="false"
          placeholder="0 3 * * *" :aria-invalid="!!scheduleError" :aria-describedby="scheduleError ? 'schedule-error cron-help' : 'cron-help'"
          @input="scheduleEdited = true" />
        <FieldDescription id="cron-help">{{ m.cronHelp }}</FieldDescription>
      </Field>
      <div v-else class="form-inline">
        <Field :data-invalid="scheduleError ? true : undefined">
          <FieldLabel for="schedule-amount">{{ m.syncEvery }}</FieldLabel>
          <Input id="schedule-amount" v-model="amount" class="number-input" type="number" min="1" step="any" name="schedule-amount"
            autocomplete="off" :aria-invalid="!!scheduleError" :aria-describedby="scheduleError ? 'schedule-error' : undefined"
            @input="intervalEdited = true; scheduleEdited = true" />
        </Field>
        <Field>
          <FieldLabel id="schedule-unit-label">{{ m.scheduleUnit }}</FieldLabel>
          <Select v-model="unit" name="schedule-unit" @update:model-value="intervalEdited = true; scheduleEdited = true">
            <SelectTrigger id="schedule-unit" aria-labelledby="schedule-unit-label" class="min-w-28"><SelectValue /></SelectTrigger>
            <SelectContent>
              <SelectItem :value="60">{{ m.minutes }}</SelectItem>
              <SelectItem :value="3600">{{ m.hours }}</SelectItem>
              <SelectItem :value="86400">{{ m.days }}</SelectItem>
            </SelectContent>
          </Select>
        </Field>
      </div>
      <FieldError v-if="scheduleError" id="schedule-error">{{ scheduleError }}</FieldError>
      <p class="text-muted-foreground" role="status">{{ !scheduleData.enabled ? m.scheduleDisabled : scheduleData.next_run_at ? m.nextRun(formatDate(scheduleData.next_run_at)) : m.scheduleWaiting }}</p>
      <Button type="submit" :disabled="scheduleSaving">{{ scheduleSaving ? m.saving : m.save }}</Button>
    </form>
    <PageNotice v-if="scheduleLoadError && !scheduleData" tone="error">{{ scheduleLoadError }}
      <template #action><Button variant="outline" size="sm" @click="loadSchedule">{{ m.retry }}</Button></template>
    </PageNotice>
  </section>
  <section class="settings-section" aria-labelledby="appearance-title">
    <h2 id="appearance-title" class="section-title">{{ m.appearance }}</h2>
    <p class="page-description">{{ m.appearanceDescription }}</p>
    <AppearanceSettings />
  </section>
  <section class="settings-section" aria-labelledby="log-title">
    <h2 id="log-title" class="section-title">{{ m.syncLog }}</h2>
    <SyncLog />
    <div v-if="status?.settings.log_file" class="terminal-command">
      <code class="wrap-anywhere">{{ status.settings.log_file }}</code>
      <Button variant="ghost" size="icon-sm" :aria-label="m.copyLogPath" :title="m.copyLogPath"
        @click="copy(status.settings.log_file, m.logPathCopied, m.copyPathUnavailable)"><Copy aria-hidden="true" /></Button>
    </div>
  </section>
</template>
