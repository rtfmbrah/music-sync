<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Pause, Play, Square } from "@lucide/vue"
import { computed, ref } from "vue"
import { Button } from "@/components/ui/button"
import { api, type Job } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"

// Pause, resume or stop a running sync. The job obeys after the track it is on, so a request
// it has not reached yet is named until it has.
const props = defineProps<{ job: Job; title: string }>()
const { refreshJobs, fail } = useWorkspace()
const busy = ref(false)
const paused = computed(() => props.job.status === "paused" && props.job.requested !== "stop")
const note = computed(() => props.job.requested === "stop" ? m.stopsSoon
  : props.job.requested === "pause" && props.job.status !== "paused" ? m.pausesSoon : "")

async function control(action: "pause" | "resume" | "stop") {
  busy.value = true
  try {
    await api.controlJob(props.job.id, action)
    await refreshJobs()
  } catch (problem) {
    fail(problem)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="job-controls">
    <p v-if="note" class="job-controls-note" role="status">{{ note }}</p>
    <Button v-if="paused" size="sm" variant="outline" :disabled="busy" :aria-label="m.resumeNamed(title)" @click="control('resume')">
      <Play aria-hidden="true" /> {{ m.resumeJob }}
    </Button>
    <Button v-else size="sm" variant="outline" :disabled="busy || !!job.requested" :aria-label="m.pauseNamed(title)" @click="control('pause')">
      <Pause aria-hidden="true" /> {{ m.pauseJob }}
    </Button>
    <Button size="sm" variant="outline" :disabled="busy || job.requested === 'stop'" :aria-label="m.stopNamed(title)" @click="control('stop')">
      <Square aria-hidden="true" /> {{ m.stopJob }}
    </Button>
  </div>
</template>
