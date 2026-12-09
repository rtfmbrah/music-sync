<script setup lang="ts">
import { m } from "@/lib/i18n"
import { AudioLines, Pencil, Play } from "@lucide/vue"
import { computed } from "vue"
import CoverArt from "@/components/CoverArt.vue"
import { Button } from "@/components/ui/button"
import type { Asset } from "@/lib/api"
import { current, play, player } from "@/lib/player"

/** `showAlbum` adds the album as a column, for lists that mix albums. */
const props = defineProps<{ asset: Asset; queue?: Asset[]; showFilename?: boolean; showAlbum?: boolean }>()
defineEmits<{ edit: [asset: Asset] }>()
const playing = computed(() => current.value?.id === props.asset.id && player.playing)
</script>

<template>
  <li class="asset-row" :data-current="current?.id === asset.id || undefined">
    <!-- The cover is the play button, as in music players. -->
    <button type="button" class="cover-play" :aria-label="playing ? m.pauseTrack(asset.title) : m.playTrack(asset.title)"
      :aria-pressed="playing" @click="play(asset, queue ?? [asset])">
      <CoverArt :url="asset.cover_url" kind="track" />
      <span class="cover-play-icon" aria-hidden="true"><AudioLines v-if="playing" :size="18" /><Play v-else :size="18" /></span>
    </button>
    <div class="record-main">
      <strong class="record-title">{{ asset.title }}</strong>
      <span class="record-meta">{{ asset.artist || m.unknownArtist }}<span v-if="asset.overridden" class="record-flag" :title="m.manualEdit">, {{ m.edited.toLowerCase() }}</span></span>
      <span v-if="showFilename" class="record-meta wrap-anywhere">{{ asset.path.split('/').at(-1) }}</span>
    </div>
    <span v-if="showAlbum" class="record-meta asset-album">{{ asset.album || m.noAlbum }}</span>
    <Button size="icon-sm" variant="ghost" :title="m.editMetadata" :aria-label="m.editTrackMetadata(asset.title)" @click="$emit('edit', asset)">
      <Pencil aria-hidden="true" />
    </Button>
  </li>
</template>
