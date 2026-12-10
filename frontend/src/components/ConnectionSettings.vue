<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Check, TriangleAlert } from "@lucide/vue"
import CookieImport from "@/components/CookieImport.vue"
import LoadingState from "@/components/LoadingState.vue"
import { formatDate } from "@/lib/format"
import { useWorkspace } from "@/lib/workspace"

// Settings → Connections: whether YouTube and Navidrome are set up, and importing YouTube cookies.
const { status, loading, refresh, report } = useWorkspace()

async function cookiesSaved() {
  report(m.cookiesSaved)
  await refresh()
}
</script>

<template>
  <section v-if="loading || status" class="settings-section" aria-labelledby="connection-title">
    <h2 id="connection-title" class="section-title">{{ m.connectionStatus }}</h2>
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
  <section id="cookies" class="settings-section" aria-labelledby="cookies-title">
    <h2 id="cookies-title" class="section-title">{{ m.importCookies }}</h2>
    <p class="page-description">{{ m.importCookiesDescription }}</p>
    <CookieImport :configured="!!status?.settings.cookies_configured" @saved="cookiesSaved" />
  </section>
</template>
