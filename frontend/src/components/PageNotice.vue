<script setup lang="ts">
import { TriangleAlert } from "@lucide/vue"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"

/**
 * A state of the page the owner should know about until it changes: a failed load, a stopped
 * service, rejected cookies or a playlist change to confirm. Results of actions use the
 * message bubble instead, and field errors stay under their field.
 */
defineProps<{ title?: string; tone?: "warning" | "error" }>()
</script>

<template>
  <Alert class="page-notice" :data-tone="tone ?? 'warning'" :role="tone === 'error' ? 'alert' : 'status'">
    <TriangleAlert aria-hidden="true" />
    <AlertTitle v-if="title">{{ title }}</AlertTitle>
    <AlertDescription>
      <p><slot /></p>
      <div v-if="$slots.action" class="page-notice-action"><slot name="action" /></div>
    </AlertDescription>
  </Alert>
</template>
