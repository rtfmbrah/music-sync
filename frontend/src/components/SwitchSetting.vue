<script setup lang="ts">
import { computed } from "vue"
import { Switch } from "@/components/ui/switch"
import type { Setting } from "@/lib/api"
import { m } from "@/lib/i18n"

/** An on/off setting that applies when it flips. One the environment sets is shown, not changed. */
const props = defineProps<{ id: string; label: string; description?: string; setting: Setting<boolean>; disabled?: boolean; error?: string }>()
const emit = defineEmits<{ change: [value: boolean] }>()
const note = computed(() => props.setting.env ? m.setByEnvironment : props.description)
</script>

<template>
  <div class="setting-row">
    <div class="setting-text">
      <label :for="id" class="setting-label">{{ label }}</label>
      <p v-if="note" :id="`${id}-note`" class="setting-note">{{ note }}</p>
      <p v-if="error" class="setting-error" role="alert">{{ error }}</p>
    </div>
    <Switch :id="id" :model-value="setting.value" :disabled="setting.env || disabled" :aria-describedby="note ? `${id}-note` : undefined"
      @update:model-value="value => emit('change', value)" />
  </div>
</template>
