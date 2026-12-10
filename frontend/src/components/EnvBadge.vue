<script setup lang="ts">
import { Lock } from "@lucide/vue"
import { m } from "@/lib/i18n"

/** Marks a setting the environment sets, so the interface shows it and cannot change it. */
</script>

<template>
  <span class="env-badge"><Lock :size="12" :stroke-width="2" aria-hidden="true" />{{ m.setByEnvironment }}</span>
</template>
