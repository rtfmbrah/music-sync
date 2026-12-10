<script setup lang="ts">
import EnvBadge from "@/components/EnvBadge.vue"
import { Switch } from "@/components/ui/switch"
import type { Setting } from "@/lib/api"

/**
 * An on/off setting that applies when it flips. One the environment sets keeps its switch,
 * locked, with a badge beside it. In a `.setting-stack` the switches share one column.
 */
const props = defineProps<{ id: string; label: string; description?: string; setting: Setting<boolean>; disabled?: boolean; error?: string }>()
const emit = defineEmits<{ change: [value: boolean] }>()
const describedby = () => [props.description && `${props.id}-note`, props.setting.env && `${props.id}-env`].filter(Boolean).join(" ") || undefined
</script>

<template>
  <div class="setting-row" :data-env="setting.env || undefined">
    <div class="setting-text">
      <label :for="id" class="setting-label">{{ label }}</label>
      <p v-if="description" :id="`${id}-note`" class="setting-note">{{ description }}</p>
      <p v-if="error" class="setting-error" role="alert">{{ error }}</p>
    </div>
    <Switch :id="id" :model-value="setting.value" :disabled="setting.env || disabled" :aria-describedby="describedby()"
      @update:model-value="value => emit('change', value)" />
    <EnvBadge v-if="setting.env" :id="`${id}-env`" />
  </div>
</template>
