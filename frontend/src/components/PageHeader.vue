<script setup lang="ts">
defineProps<{ title: string; description?: string }>()
</script>

<template>
  <header class="page-header">
    <div>
      <slot name="before" />
      <h1>{{ title }}</h1>
      <p v-if="description" class="page-description">{{ description }}</p>
      <slot />
    </div>
    <div v-if="$slots.actions" class="page-actions"><slot name="actions" /></div>
  </header>
</template>
