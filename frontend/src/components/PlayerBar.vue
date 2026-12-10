<script setup lang="ts">
import { m } from "@/lib/i18n"
import { MicVocal, Pause, Play, SkipBack, SkipForward, Volume1, Volume2, VolumeX, X } from "@lucide/vue"
import CoverArt from "@/components/CoverArt.vue"
import { computed } from "vue"
import { Button } from "@/components/ui/button"
import { lyricsPanel, openLyrics } from "@/lib/lyrics"
import { current, next, player, previous, seek, setVolume, stop, toggle, toggleMute } from "@/lib/player"

const shownVolume = computed(() => player.muted ? 0 : Math.round(player.volume * 100))

// On a desktop the scroll wheel over the player changes the volume: 5 % per wheel step, or
// 1 % with Shift held. Browsers turn Shift + wheel into horizontal scrolling, so deltaX counts.
let wheelDistance = 0
const WHEEL_STEP = 100
function wheel(event: WheelEvent) {
  if (!window.matchMedia("(min-width: 921px)").matches) return
  event.preventDefault()
  const delta = event.deltaY || (event.shiftKey ? event.deltaX : 0)
  wheelDistance += event.deltaMode === WheelEvent.DOM_DELTA_LINE ? delta * 33 : delta
  const steps = Math.trunc(wheelDistance / WHEEL_STEP)
  if (!steps) return
  wheelDistance -= steps * WHEEL_STEP
  setVolume((shownVolume.value - steps * (event.shiftKey ? 1 : 5)) / 100)
}

function clock(seconds: number) {
  const whole = Math.max(0, Math.floor(seconds))
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`
}
</script>

<template>
  <section v-if="current" class="player-bar" :aria-label="m.player" @wheel="wheel">
    <div class="player-inner">
      <div class="player-now">
        <CoverArt :url="current.cover_url" kind="track" />
        <div class="record-main player-track">
          <strong class="record-title" :title="current.title">{{ current.title }}</strong>
          <span class="record-meta" :title="player.failed ? undefined : current.artist ?? undefined">{{ player.failed ? m.playbackFailed : current.artist || m.unknownArtist }}</span>
        </div>
      </div>
      <div class="player-center">
        <div class="player-controls">
          <Button variant="ghost" size="icon" class="player-previous" :aria-label="m.previousTrack" :title="m.previousTrack" @click="previous"><SkipBack aria-hidden="true" /></Button>
          <Button size="icon" :aria-label="player.playing ? m.pause : m.play" :title="player.playing ? m.pause : m.play" @click="toggle">
            <Pause v-if="player.playing" aria-hidden="true" /><Play v-else aria-hidden="true" />
          </Button>
          <Button variant="ghost" size="icon" :disabled="player.index >= player.queue.length - 1" :aria-label="m.nextTrack" :title="m.nextTrack" @click="next"><SkipForward aria-hidden="true" /></Button>
        </div>
        <div class="player-seek">
          <span aria-hidden="true">{{ clock(player.time) }}</span>
          <input class="seek" type="range" min="0" :max="player.duration || 0" step="1" :value="player.time" :disabled="!player.duration"
            :style="{ '--played': `${player.duration ? 100 * player.time / player.duration : 0}%` }"
            :aria-label="m.position" :aria-valuetext="`${clock(player.time)} / ${clock(player.duration)}`"
            @input="seek(Number(($event.target as HTMLInputElement).value))" />
          <span aria-hidden="true">{{ clock(player.duration) }}</span>
        </div>
      </div>
      <div class="player-tools">
        <div class="player-volume">
          <Button variant="ghost" size="icon-sm" :aria-label="player.muted ? m.unmute : m.mute" :title="player.muted ? m.unmute : m.mute" :aria-pressed="player.muted" @click="toggleMute">
            <VolumeX v-if="player.muted || player.volume === 0" aria-hidden="true" /><Volume1 v-else-if="player.volume < 0.5" aria-hidden="true" /><Volume2 v-else aria-hidden="true" />
          </Button>
          <input class="seek volume" type="range" min="0" max="100" step="1" :value="shownVolume"
            :aria-label="m.volume" :aria-valuetext="`${shownVolume}%`"
            @input="setVolume(Number(($event.target as HTMLInputElement).value) / 100)" />
          <output class="volume-value" aria-hidden="true">{{ shownVolume }}%</output>
        </div>
        <Button variant="ghost" size="icon-sm" class="player-lyrics" :aria-label="m.showLyrics" :title="m.showLyrics"
          :aria-pressed="lyricsPanel.id === current.id" @click="openLyrics(current.id)"><MicVocal aria-hidden="true" /></Button>
        <Button variant="ghost" size="icon-sm" class="player-close" :aria-label="m.closePlayer" :title="m.closePlayer" @click="stop"><X aria-hidden="true" /></Button>
      </div>
    </div>
  </section>
</template>
