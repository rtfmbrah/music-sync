<script setup lang="ts">
import { m } from "@/lib/i18n"
import { computed } from "vue"
import { Activity, Check, Circle, Clock3, TriangleAlert } from "@lucide/vue"
import TrackNotes from "@/components/TrackNotes.vue"
import type { Job, JobStep, Source, TrackNote } from "@/lib/api"
import { formatClock, formatDuration, isActive, isProblem, sourceName } from "@/lib/format"

const props = defineProps<{ job: Job; sources: Source[] }>()

type State = "start" | "active" | "done" | "problem" | "waiting"
interface Row { key: string; state: State; label: string; summary?: string; time?: string; took?: string; notes?: TrackNote[]; live?: boolean }

function stepLabel(step: JobStep) {
  if (step.kind === "source") {
    const source = props.sources.find(item => item.id === step.source_id)
    return source ? sourceName(source) : m.removedSource
  }
  return { releases: m.stepReleases, artwork: m.stepArtwork, lyrics: m.stepLyrics, loudness: m.stepLoudness }[step.kind] ?? step.kind
}

function stepState(step: JobStep): State {
  if (step.outcome === "running") return isActive(props.job) ? "active" : "problem"
  return step.outcome === "problem" ? "problem" : step.outcome === "waiting" ? "waiting" : "done"
}

// The job as a route: where it started, each source and library step, and where it ended.
const rows = computed<Row[]>(() => {
  const { job } = props
  const rows: Row[] = []
  if (job.started_at != null)
    rows.push({ key: "start", state: "start", label: m.jobStarted, time: formatClock(job.started_at) })
  for (const [index, step] of (job.steps ?? []).entries()) {
    const state = stepState(step)
    const stopped = step.outcome === "running" && !isActive(job)
    rows.push({
      key: `step-${index}`,
      state,
      label: stepLabel(step),
      // A running step's progress is the job's own line above the route, so it is not repeated here.
      summary: stopped ? m.stepStopped : step.outcome === "running" ? undefined : step.summary || undefined,
      time: formatClock(step.started_at),
      took: step.finished_at ? formatDuration(step.started_at, step.finished_at) : undefined,
      notes: step.tracks?.length ? step.tracks : undefined,
      live: state === "active",
    })
  }
  if (!isActive(job) && job.completed_at != null) {
    rows.push({
      key: "end",
      state: isProblem(job) ? "problem" : ["cooldown", "skipped"].includes(job.status) ? "waiting" : "done",
      // The header already says how it ended; the route only marks where it did.
      label: job.status === "stopped" ? m.jobStopped : job.status === "cooldown" ? m.jobPaused : m.jobFinished,
      time: formatClock(job.completed_at),
      took: job.started_at != null ? formatDuration(job.started_at, job.completed_at) : undefined,
    })
  }
  return rows
})
</script>

<template>
  <ol class="job-steps" :aria-label="m.jobSteps">
    <li v-for="row in rows" :key="row.key" class="job-step" :data-state="row.state">
      <span class="job-step-mark" aria-hidden="true">
        <Circle v-if="row.state === 'start'" :size="10" />
        <Activity v-else-if="row.state === 'active'" :size="14" />
        <TriangleAlert v-else-if="row.state === 'problem'" :size="14" />
        <Clock3 v-else-if="row.state === 'waiting'" :size="14" />
        <Check v-else :size="14" />
      </span>
      <div class="job-step-text">
        <span class="job-step-label">{{ row.label }}</span>
        <span v-if="row.summary" class="job-step-summary">{{ row.summary }}</span>
        <TrackNotes v-if="row.notes" :notes="row.notes" :live="!!row.live" />
      </div>
      <span class="job-step-time">
        <time v-if="row.time">{{ row.time }}</time>
        <span v-if="row.took">{{ row.took }}</span>
      </span>
    </li>
  </ol>
</template>
