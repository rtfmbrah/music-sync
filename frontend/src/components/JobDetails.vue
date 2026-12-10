<script setup lang="ts">
import { m } from "@/lib/i18n"
import { computed } from "vue"
import { Activity, Check, Clock3, TriangleAlert } from "@lucide/vue"
import { Progress } from "@/components/ui/progress"
import type { Job } from "@/lib/api"
import { formatDate, isActive, isProblem, jobLabel, number, phaseLabel } from "@/lib/format"

const props = defineProps<{ job: Job; title: string }>()
const active = computed(() => isActive(props.job))
// A bar only helps while the job runs; afterwards the message says how far it got.
const progress = computed(() => {
  const { current, total } = props.job
  return active.value && current != null && total != null && total > 1 ? Math.max(0, Math.min(100, 100 * current / total)) : undefined
})
const paused = computed(() => props.job.status === "paused")
const state = computed(() => paused.value ? "waiting" : active.value ? "active" : isProblem(props.job) ? "problem"
  : ["cooldown", "skipped", "stopped"].includes(props.job.status) ? "waiting" : "done")
// One line says how the job stands: in the job's own words when it has them (what it is doing
// now, or how it ended), otherwise by its phase or status.
// A paused job keeps the words of the step it paused in, so it says only that it is paused.
const statusText = computed(() => paused.value ? jobLabel("paused") : props.job.message
  || (active.value && !paused.value && props.job.phase && props.job.phase !== props.job.status ? phaseLabel(props.job.phase) : jobLabel(props.job.status)))
const time = computed(() => props.job.completed_at ?? props.job.started_at)
</script>

<template>
  <div class="job-details">
    <div class="job-line">
      <span class="job-icon" :data-state="state" aria-hidden="true">
        <TriangleAlert v-if="state === 'problem'" :size="16" />
        <Activity v-else-if="state === 'active'" :size="16" />
        <Clock3 v-else-if="state === 'waiting'" :size="16" />
        <Check v-else :size="16" />
      </span>
      <p class="min-w-0 wrap-anywhere"><strong class="font-semibold">{{ title }}</strong>
        <span class="job-status" :class="state === 'problem' ? 'text-destructive' : 'text-muted-foreground'">{{ statusText }}</span></p>
      <span v-if="time || $slots.aside" class="job-aside">
        <span v-if="time" class="job-time">{{ formatDate(time) }}</span>
        <slot name="aside" />
      </span>
    </div>
    <div v-if="progress !== undefined" class="job-progress">
      <Progress :model-value="progress" :aria-label="m.progress" />
      <span v-if="job.current != null && job.total != null">{{ number(job.current) }} / {{ number(job.total) }}</span>
    </div>
  </div>
</template>
