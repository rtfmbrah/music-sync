<script setup lang="ts">
import { nextTick, onMounted, onUnmounted, ref } from "vue"
import { m } from "@/lib/i18n"
import { ArrowDownToLine, Pause, Play } from "@lucide/vue"
import { Button } from "@/components/ui/button"
import LoadingState from "@/components/LoadingState.vue"

const lines = ref<string[]>([])
const loaded = ref(false)
const failed = ref(false)
const paused = ref(false)
const following = ref(true)
const viewport = ref<HTMLElement | null>(null)
let timer: ReturnType<typeof setTimeout> | undefined
let controller: AbortController | undefined
let active = false

function stop() {
  clearTimeout(timer)
  controller?.abort()
  controller = undefined
}

function scrollToLatest() {
  following.value = true
  if (viewport.value) viewport.value.scrollTop = viewport.value.scrollHeight
}

function onScroll() {
  const element = viewport.value
  if (element) following.value = element.scrollHeight - element.scrollTop - element.clientHeight < 40
}

async function poll() {
  if (!active || paused.value || document.hidden || controller) return
  const request = new AbortController()
  controller = request
  try {
    const response = await fetch("/api/logs/sync", { signal: AbortSignal.any([request.signal, AbortSignal.timeout(10000)]), headers: { Accept: "application/json" } })
    if (!response.ok) throw new Error("Log unavailable")
    const data: unknown = await response.json()
    if (!data || typeof data !== "object" || !("lines" in data) || !Array.isArray(data.lines) || !data.lines.every(line => typeof line === "string")) throw new Error("Invalid log response")
    if (request.signal.aborted) return
    lines.value = data.lines
    loaded.value = true
    failed.value = false
    await nextTick()
    if (following.value) scrollToLatest()
  } catch {
    if (!request.signal.aborted) failed.value = true
  } finally {
    if (controller === request) {
      controller = undefined
      if (active && !paused.value && !document.hidden) timer = setTimeout(poll, 2000)
    }
  }
}

function togglePause() {
  paused.value = !paused.value
  if (paused.value) stop()
  else { scrollToLatest(); void poll() }
}

function showLatest() {
  scrollToLatest()
  viewport.value?.focus()
}

function retry() {
  viewport.value?.focus()
  stop()
  void poll()
}

function visibilityChanged() {
  if (document.hidden) stop()
  else void poll()
}

onMounted(() => { active = true; document.addEventListener("visibilitychange", visibilityChanged); void poll() })
onUnmounted(() => { active = false; stop(); document.removeEventListener("visibilitychange", visibilityChanged) })
</script>

<template>
  <div class="sync-log-controls">
    <p class="sync-log-status" role="status">{{ paused ? m.logPaused : failed ? (loaded ? m.logStale : m.logUnavailable) : loaded ? m.logFollowing : m.logLoading }}</p>
    <div class="sync-log-actions">
      <Button v-if="failed && !paused" variant="outline" size="sm" @click="retry">{{ m.retry }}</Button>
      <Button v-if="!following && lines.length" variant="ghost" size="icon" :aria-label="m.logLatest" :title="m.logLatest" @click="showLatest">
        <ArrowDownToLine aria-hidden="true" /></Button>
      <Button variant="ghost" size="icon" :aria-label="paused ? m.logResume : m.logPause" :title="paused ? m.logResume : m.logPause" @click="togglePause">
        <Play v-if="paused" aria-hidden="true" /><Pause v-else aria-hidden="true" /></Button>
    </div>
  </div>
  <div ref="viewport" class="sync-log-output" tabindex="0" role="region" :aria-label="m.logOutput" @scroll="onScroll">
    <pre v-if="lines.length">{{ lines.join('\n') }}</pre>
    <LoadingState v-else-if="!loaded && !failed && !paused" kind="lines" :count="6" :label="m.logLoading" />
    <p v-else>{{ loaded ? m.logEmpty : failed ? m.logUnavailable : m.logPaused }}</p>
  </div>
</template>
