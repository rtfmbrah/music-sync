<script setup lang="ts">
import { useTemplateRef } from "vue"
import { coverTypes, maxCoverBytes } from "@/lib/api"
import { m } from "@/lib/i18n"

// A hidden file picker for a cover image. The trigger is the parent's own button.
const emit = defineEmits<{ pick: [file: File], invalid: [message: string] }>()
const input = useTemplateRef<HTMLInputElement>("input")

function choose() {
  const file = input.value?.files?.[0]
  if (input.value) input.value.value = ""
  if (!file) return
  if (!coverTypes.includes(file.type)) emit("invalid", m.coverWrongType)
  else if (file.size > maxCoverBytes) emit("invalid", m.coverTooLarge)
  else emit("pick", file)
}

defineExpose({ open: () => input.value?.click() })
</script>

<template>
  <input ref="input" type="file" class="sr-only" tabindex="-1" aria-hidden="true" :accept="coverTypes.join(',')" @change="choose" />
</template>
