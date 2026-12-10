<script setup lang="ts">
import { useDocumentVisibility, useEventListener, useIntervalFn } from "@vueuse/core"
import { computed, ref, watch } from "vue"
import ConnectionOverview, { type Connection } from "@/components/ConnectionOverview.vue"
import NavidromeSettings from "@/components/NavidromeSettings.vue"
import PageNotice from "@/components/PageNotice.vue"
import YouTubeSettings from "@/components/YouTubeSettings.vue"
import { Button } from "@/components/ui/button"
import { Skeleton } from "@/components/ui/skeleton"
import { api } from "@/lib/api"
import { m } from "@/lib/i18n"
import { useOptions } from "@/lib/options"
import { messageOf, useWorkspace } from "@/lib/workspace"

// Settings → Connections: every service at a glance, then each one's settings. The glance
// refreshes every minute while the page is in view and when the window comes back. Navidrome
// is asked whether it answers only when the tab opens, after a save and on request.
const { status, refresh, report } = useWorkspace()
const { options, loadError, load, save, forgetNavidrome } = useOptions()

const reached = ref<{ version?: string | null; error?: string }>()
const refreshing = ref(false)
let last = 0

async function check() {
  if (!options.value?.navidrome.ready) {
    reached.value = undefined
    return
  }
  try {
    reached.value = { version: (await api.checkNavidrome()).version }
  } catch (failure) {
    reached.value = { error: messageOf(failure) }
  }
}

async function update(withCheck = false) {
  if (refreshing.value) return
  refreshing.value = true
  last = Date.now()
  try {
    await Promise.all([refresh(), load()])
    if (withCheck) await check()
  } finally {
    refreshing.value = false
  }
}

const once = watch(options, (value) => {
  if (!value) return
  void check()
  once()
})
const visible = useDocumentVisibility()
useIntervalFn(() => { if (visible.value === "visible") void update() }, 60_000)
// Coming back from another window or a file dialog: at most once in ten seconds.
useEventListener(window, "focus", () => { if (Date.now() - last > 10_000) void update() })

const connections = computed<Connection[]>(() => {
  const settings = status.value?.settings
  const navidrome = options.value?.navidrome
  const youtube: Connection = !settings?.cookies_configured
    ? { id: "youtube", name: "YouTube", ok: false, state: m.noCookies }
    : settings.cookies_rejected_at
      ? { id: "youtube", name: "YouTube", ok: false, state: m.cookiesRejectedShort }
      : { id: "youtube", name: "YouTube", ok: true, state: m.signedIn }
  const nav: Connection = !navidrome?.ready
    ? { id: "navidrome", name: "Navidrome", ok: false, state: m.notSetUp }
    : reached.value?.error
      ? { id: "navidrome", name: "Navidrome", ok: false, state: m.notReachable }
      : { id: "navidrome", name: "Navidrome", ok: true, state: navidrome.publish.value ? m.publishing : m.publishingOff }
  return [youtube, nav]
})

async function cookiesSaved() {
  report(m.cookiesSaved)
  await refresh()
}

async function navidromeSaved() {
  report(m.navidromeSaved)
  await check()
}

async function forget() {
  const refusal = await forgetNavidrome()
  if (!refusal) reached.value = undefined
  return refusal
}
</script>

<template>
  <template v-if="options && status">
    <ConnectionOverview :connections="connections" :refreshing="refreshing" @refresh="update(true)" />
    <YouTubeSettings :youtube="options.youtube" :cookies-configured="status.settings.cookies_configured"
      :cookies-rejected-at="status.settings.cookies_rejected_at" :save="save" @cookies-saved="cookiesSaved" />
    <NavidromeSettings :navidrome="options.navidrome" :save="save" :forget="forget" @saved="navidromeSaved" />
  </template>
  <PageNotice v-else-if="loadError" tone="error">{{ loadError }}
    <template #action><Button variant="outline" size="sm" @click="update()">{{ m.retry }}</Button></template>
  </PageNotice>
  <div v-else class="connection-loading" aria-hidden="true">
    <div class="connection-overview">
      <ul>
        <li v-for="index in 2" :key="index" class="connection-item"><Skeleton class="size-6" /><Skeleton class="skeleton-line w-24" /><Skeleton class="skeleton-meta w-16" /></li>
      </ul>
    </div>
    <div class="settings-section">
      <Skeleton class="skeleton-line w-28" />
      <Skeleton class="mt-4 h-28 w-full max-w-lg" />
      <div class="mt-4 flex gap-3"><Skeleton class="h-9 w-32" /><Skeleton class="h-9 w-36" /></div>
    </div>
  </div>
</template>
