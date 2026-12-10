<script setup lang="ts">
import CoverArt from "@/components/CoverArt.vue"

// One playlist row. Both playlist columns use it, so rows line up at the same height:
// titles stay on one line and the full title remains available to pointer and screen reader.
// `index` replaces the number, for a drag handle; `meta` sits after the title. With `to` the
// title opens the track elsewhere in the app.
defineProps<{ position: number; title: string; cover?: string | null; to?: string }>()
</script>

<template>
  <li class="track-row">
    <span class="track-index" aria-hidden="true"><slot name="index">{{ position }}</slot></span>
    <CoverArt :url="cover" kind="track" size="track" />
    <RouterLink v-if="to" :to="to" class="track-title track-link" :title="title">{{ title }}</RouterLink>
    <span v-else class="track-title" :title="title">{{ title }}</span>
    <slot name="meta" />
    <span v-if="$slots.actions" class="item-actions"><slot name="actions" /></span>
  </li>
</template>
