<script setup lang="ts">
import { Disc3, ListMusic, Music2 } from "@lucide/vue"
import { computed, ref, useTemplateRef, watch } from "vue"
import { useNearScreen } from "@/lib/visible"

// Cover art of a playlist, a track or an album; a plain glyph stands in until one exists.
const props = withDefaults(defineProps<{
  url?: string | null
  kind?: "playlist" | "track" | "album"
  size?: "track" | "row" | "header" | "fill"
}>(), { kind: "playlist", size: "row" })
const failed = ref(false)
const near = useNearScreen(useTemplateRef<HTMLElement>("frame"))
watch(() => props.url, () => { failed.value = false })
// "fill" takes the width of its container, as on the Sources tiles.
const pixels = computed(() => ({ track: 28, row: 40, header: 72, fill: 96 })[props.size])
const glyph = computed(() => ({ playlist: ListMusic, track: Music2, album: Disc3 })[props.kind])
</script>

<template>
  <span ref="frame" class="cover-art" :data-size="size">
    <img v-if="url && !failed && near" :src="url" alt="" :width="pixels" :height="pixels" loading="lazy" decoding="async" @error="failed = true" />
    <component :is="glyph" v-else-if="!url || failed" :size="Math.round(pixels * 0.42)" aria-hidden="true" />
  </span>
</template>
