<script setup lang="ts">
/**
 * The Music Sync mark: the sync arrows of RefreshCw around three audio levels, drawn on
 * lucide's 24 px grid with its stroke so it sits with the navigation icons.
 */
withDefaults(defineProps<{ size?: number }>(), { size: 20 })
</script>

<template>
  <svg class="brand-mark" :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"
    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/>
    <path d="M21 3v5h-5"/>
    <path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/>
    <path d="M8 16H3v5"/>
    <path d="M8.5 10.5v3"/>
    <path d="M12 8v8"/>
    <path d="M15.5 11v2"/>
  </svg>
</template>
