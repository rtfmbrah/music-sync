<script setup lang="ts">
// What an empty list will hold and the one action that fills it.
defineProps<{ title: string; description?: string }>()
</script>

<template>
  <div class="empty-state">
    <p class="empty-state-title">{{ title }}</p>
    <p v-if="description" class="empty-state-description">{{ description }}</p>
    <div v-if="$slots.default" class="empty-state-action"><slot /></div>
  </div>
</template>
