<script setup lang="ts">
import { ref } from "vue"
import CookieImport from "@/components/CookieImport.vue"
import NumberSetting from "@/components/NumberSetting.vue"
import PlatformMark from "@/components/PlatformMark.vue"
import SwitchSetting from "@/components/SwitchSetting.vue"
import type { Options, OptionsChange } from "@/lib/api"
import { m } from "@/lib/i18n"

// Settings → Connections → YouTube: the cookies syncs sign in with, the web API, and how
// gently requests are paced.
const props = defineProps<{
  youtube: Options["youtube"]
  cookiesConfigured: boolean
  cookiesRejectedAt?: string | null
  /** Saves a change and resolves to why it was refused, or to "". */
  save: (change: OptionsChange) => Promise<string>
}>()
const emit = defineEmits<{ cookiesSaved: [] }>()

type Key = "pace_seconds" | "hourly_budget" | "cooldown_seconds" | "youtube_music"
const errors = ref<Partial<Record<Key, string>>>({})
async function change(key: Key, value: number | boolean) {
  const error = await props.save({ [key]: value })
  errors.value = { ...errors.value, [key]: error }
}
</script>

<template>
  <section id="youtube" class="settings-section connection-section" aria-labelledby="youtube-title">
    <h2 id="youtube-title" class="section-title connection-title" tabindex="-1"><PlatformMark platform="youtube" :size="20" /> YouTube</h2>
    <div id="cookies" class="connection-block">
      <CookieImport :configured="cookiesConfigured" :rejected-at="cookiesRejectedAt" @saved="emit('cookiesSaved')" />
    </div>
    <SwitchSetting id="youtube-music" :label="m.youtubeMusicApi" :description="m.youtubeMusicApiNote" :setting="youtube.youtube_music"
      :error="errors.youtube_music" @change="value => change('youtube_music', value)" />
    <fieldset class="connection-block">
      <legend class="setting-label">{{ m.requestPacing }}</legend>
      <p class="setting-note">{{ m.requestPacingNote }}</p>
      <div class="number-settings">
        <NumberSetting id="pace-seconds" :label="m.paceSeconds" :unit="m.secondsUnit" :min="5" :setting="youtube.pace_seconds"
          :error="errors.pace_seconds" @change="value => change('pace_seconds', value)" />
        <NumberSetting id="hourly-budget" :label="m.hourlyBudget" :unit="m.perHourUnit" :min="1" :setting="youtube.hourly_budget"
          :error="errors.hourly_budget" @change="value => change('hourly_budget', value)" />
        <NumberSetting id="cooldown" :label="m.cooldownSetting" :unit="m.minutesUnit" :min="1" :scale="60" :setting="youtube.cooldown_seconds"
          :error="errors.cooldown_seconds" @change="value => change('cooldown_seconds', value)" />
      </div>
    </fieldset>
  </section>
</template>
