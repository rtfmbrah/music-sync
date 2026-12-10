<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Copy } from "@lucide/vue"
import { onMounted, onUnmounted, ref } from "vue"
import PageNotice from "@/components/PageNotice.vue"
import SyncLog from "@/components/SyncLog.vue"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api, ApiError, type Schedule } from "@/lib/api"
import { formatDate } from "@/lib/format"
import { messageOf, useWorkspace } from "@/lib/workspace"

// Settings → Sync: when syncs run on their own, and the log of what they did.
const { status, report, fail } = useWorkspace()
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
onMounted(() => { void loadSchedule(); schedulePoll = setInterval(loadSchedule, 30_000) })
onUnmounted(() => clearInterval(schedulePoll))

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
