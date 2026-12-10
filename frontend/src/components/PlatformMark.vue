<script setup lang="ts">
import { Disc3 } from "@lucide/vue"

/**
 * The mark of a connected service, drawn on lucide's 24 px grid with its stroke. Each service
 * has its own colour from the accent swatches, so it is told apart at a glance. YouTube's is its play button; Navidrome has no mark in the set, so a
 * record stands in for it.
 */
withDefaults(defineProps<{ platform: "youtube" | "navidrome"; size?: number }>(), { size: 24 })
</script>

<template>
  <svg v-if="platform === 'youtube'" class="platform-mark" data-platform="youtube" :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"
    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M2.5 17a24.12 24.12 0 0 1 0-10 2 2 0 0 1 1.4-1.4 49.56 49.56 0 0 1 16.2 0A2 2 0 0 1 21.5 7a24.12 24.12 0 0 1 0 10 2 2 0 0 1-1.4 1.4 49.55 49.55 0 0 1-16.2 0A2 2 0 0 1 2.5 17" />
    <path d="m10 15 5-3-5-3z" />
  </svg>
  <Disc3 v-else class="platform-mark" data-platform="navidrome" :size="size" :stroke-width="1.75" aria-hidden="true" />
</template>
