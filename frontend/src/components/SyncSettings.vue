<script setup lang="ts">
import { m } from "@/lib/i18n"
import { useIntervalFn, useNow } from "@vueuse/core"
import { Copy } from "@lucide/vue"
import { computed } from "vue"
import CronField from "@/components/CronField.vue"
import DurationField from "@/components/DurationField.vue"
import PageNotice from "@/components/PageNotice.vue"
import SyncLog from "@/components/SyncLog.vue"
import { Button } from "@/components/ui/button"
import { FieldError } from "@/components/ui/field"
import { Skeleton } from "@/components/ui/skeleton"
import { Switch } from "@/components/ui/switch"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { formatDate, formatRelative } from "@/lib/format"
import { useSchedule } from "@/lib/schedule"
import { useWorkspace } from "@/lib/workspace"

// Settings → Sync: when syncs run on their own, and the log of what they did.
const { status, report, fail } = useWorkspace()
const { saved, enabled, mode, minutes, cron, error, loadError, load } = useSchedule()

const now = useNow({ scheduler: tick => useIntervalFn(tick, 30_000) })
const next = computed(() => {
  const value = saved.value
  if (!value?.enabled) return { text: m.scheduleDisabled }
  if (!value.next_run_at) return { text: m.scheduleWaiting }
  return { text: m.nextSync(formatRelative(value.next_run_at, now.value.getTime())), at: formatDate(value.next_run_at), iso: value.next_run_at }
})
const errorId = computed(() => error.value ? "schedule-error" : undefined)

function chooseMode(value: unknown) {
  if (value === "interval" || value === "cron") mode.value = value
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
  <section class="settings-section" aria-labelledby="schedule-title">
    <h2 id="schedule-title" class="section-title">{{ m.scheduleTitle }}</h2>
    <div v-if="saved" class="schedule">
      <div class="schedule-bar">
        <label class="switch-label" for="schedule-enabled"><Switch id="schedule-enabled" v-model="enabled" /> {{ m.automaticSync }}</label>
        <ToggleGroup :model-value="mode" variant="outline" type="single" size="sm" :aria-label="m.scheduleTiming" @update:model-value="chooseMode">
          <ToggleGroupItem value="interval">{{ m.scheduleInterval }}</ToggleGroupItem>
          <ToggleGroupItem value="cron">{{ m.scheduleCron }}</ToggleGroupItem>
        </ToggleGroup>
      </div>
      <template v-if="mode === 'interval'">
        <DurationField id="schedule-interval" v-model="minutes" :label="m.syncInterval" :invalid="!!error" :describedby="errorId" />
        <div class="schedule-presets" role="group" :aria-label="m.quickChoices">
          <Button v-for="preset in m.intervalPresets" :key="preset.minutes" variant="outline" size="sm" :aria-pressed="minutes === preset.minutes"
            @click="minutes = preset.minutes">{{ preset.text }}</Button>
        </div>
      </template>
      <template v-else>
        <CronField id="schedule-cron" v-model="cron" :invalid="!!error" :describedby="errorId" />
        <div class="schedule-presets" role="group" :aria-label="m.quickChoices">
          <Button v-for="preset in m.cronPresets" :key="preset.cron" variant="outline" size="sm" :aria-pressed="cron.trim() === preset.cron"
            @click="cron = preset.cron">{{ preset.text }}</Button>
        </div>
      </template>
      <FieldError v-if="error" id="schedule-error">{{ error }}</FieldError>
      <p class="schedule-next" role="status">
        <span>{{ next.text }}</span>
        <time v-if="next.at" :datetime="next.iso">{{ next.at }}</time>
      </p>
    </div>
    <div v-else-if="!loadError" class="schedule" aria-hidden="true">
      <div class="schedule-bar"><Skeleton class="h-5 w-36" /><Skeleton class="h-8 w-40" /></div>
      <Skeleton class="h-16 w-72 max-w-full" />
      <div class="schedule-presets"><Skeleton v-for="index in 5" :key="index" class="h-8 w-18" /></div>
      <Skeleton class="skeleton-line w-56" />
    </div>
    <PageNotice v-else tone="error">{{ loadError }}
      <template #action><Button variant="outline" size="sm" @click="load">{{ m.retry }}</Button></template>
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
