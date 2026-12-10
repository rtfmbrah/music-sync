<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Check, Upload } from "@lucide/vue"
import { computed, ref, useTemplateRef } from "vue"
import { Button } from "@/components/ui/button"
import { FieldError } from "@/components/ui/field"
import { Textarea } from "@/components/ui/textarea"
import { api } from "@/lib/api"
import { formatDate } from "@/lib/format"
import { messageOf } from "@/lib/workspace"

// Cookies come from the browser that shows the UI: pasted into the field, or uploaded from a
// file, which saves at once. The export goes straight to the service, which stores it
// privately. It is never shown again.
const props = defineProps<{ configured: boolean; rejectedAt?: string | null }>()
const emit = defineEmits<{ saved: [] }>()
const maxBytes = 512 * 1024

const pasted = ref("")
const file = useTemplateRef<HTMLInputElement>("file")
const error = ref("")
const saving = ref(false)

const state = computed(() => {
  if (!props.configured) return { text: m.noCookies }
  if (props.rejectedAt) return { text: m.cookiesRejected(formatDate(props.rejectedAt)), problem: true }
  return { text: m.cookiesStored, ok: true }
})

function clean(text: string) {
  return text.replace(/^﻿/, "").trimStart()
}

function problem(text: string) {
  if (!text) return m.cookiesMissing
  if (new Blob([text]).size > maxBytes) return m.cookiesTooLarge
  if (!text.startsWith("# Netscape HTTP Cookie File") && !text.startsWith("# HTTP Cookie File")) return m.cookiesFormat
  return ""
}

async function store(content: string) {
  error.value = problem(content)
  if (error.value) return false
  saving.value = true
  try {
    await api.saveCookies(content)
    emit("saved")
    return true
  } catch (failure) {
    error.value = messageOf(failure)
    return false
  } finally {
    saving.value = false
  }
}

async function save() {
  if (await store(clean(pasted.value))) pasted.value = ""
}

async function upload(event: Event) {
  const input = event.target as HTMLInputElement
  const chosen = input.files?.[0]
  input.value = ""
  if (!chosen) return
  if (chosen.size > maxBytes) {
    error.value = m.cookiesTooLarge
    return
  }
  await store(clean(await chosen.text()))
}
</script>

<template>
  <form class="cookie-form" novalidate @submit.prevent="save">
    <div class="cookie-head">
      <label for="cookie-text" class="setting-label">{{ m.cookies }}</label>
      <span class="cookie-state" :data-problem="state.problem || undefined" :data-ok="state.ok || undefined">
        <Check v-if="state.ok" :size="14" :stroke-width="2.25" aria-hidden="true" />{{ state.text }}</span>
    </div>
    <Textarea id="cookie-text" v-model="pasted" name="cookie-text" autocomplete="off" :spellcheck="false"
      placeholder="# Netscape HTTP Cookie File" :aria-invalid="!!error" :aria-describedby="error ? 'cookie-error' : undefined" />
    <FieldError v-if="error" id="cookie-error" role="alert">{{ error }}</FieldError>
    <div class="cookie-actions">
      <input ref="file" type="file" accept=".txt,text/plain" class="sr-only" tabindex="-1" :aria-label="m.uploadCookieFile" @change="upload" />
      <Button type="button" variant="outline" :disabled="saving" @click="file?.click()"><Upload aria-hidden="true" /> {{ m.uploadCookieFile }}</Button>
      <Button type="submit" :disabled="saving || !pasted.trim()">{{ saving ? m.saving : configured ? m.replaceCookies : m.saveCookies }}</Button>
    </div>
  </form>
</template>
