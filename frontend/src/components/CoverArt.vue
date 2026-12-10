<script setup lang="ts">
import { Disc3, ListMusic, Music2 } from "@lucide/vue"
import { computed, ref, useTemplateRef, watch } from "vue"
import { useNearScreen } from "@/lib/visible"

// Cover art of a playlist, a track or an album; a plain glyph stands in until one exists.
// A playlist without a cover shows its first four track covers, or the first one alone.
const props = withDefaults(defineProps<{
  url?: string | null
  collage?: string[]
  kind?: "playlist" | "track" | "album"
  size?: "track" | "row" | "header" | "large" | "fill"
}>(), { kind: "playlist", size: "row" })
const failed = ref(false)
const near = useNearScreen(useTemplateRef<HTMLElement>("frame"))
const tiles = computed(() => !props.url && (props.collage?.length ?? 0) >= 4 ? props.collage!.slice(0, 4) : [])
const shown = computed(() => props.url || (tiles.value.length ? null : props.collage?.[0]))
watch(shown, () => { failed.value = false })
// "fill" takes the width of its container, as on the Sources tiles.
const pixels = computed(() => ({ track: 28, row: 40, header: 72, large: 208, fill: 96 })[props.size])
const glyph = computed(() => ({ playlist: ListMusic, track: Music2, album: Disc3 })[props.kind])
</script>

<template>
  <span ref="frame" class="cover-art" :data-size="size" :data-collage="tiles.length ? '' : undefined">
    <template v-if="tiles.length">
      <img v-for="tile in near ? tiles : []" :key="tile" :src="tile" alt="" :width="pixels / 2" :height="pixels / 2"
        loading="lazy" decoding="async" @error="($event.target as HTMLImageElement).style.visibility = 'hidden'" />
    </template>
    <img v-else-if="shown && !failed && near" :src="shown" alt="" :width="pixels" :height="pixels" loading="lazy" decoding="async" @error="failed = true" />
    <component :is="glyph" v-else-if="!shown || failed" :size="Math.round(pixels * 0.42)" aria-hidden="true" />
  </span>
</template>
