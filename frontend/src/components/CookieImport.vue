<script setup lang="ts">
import { m } from "@/lib/i18n"
import { FileUp } from "@lucide/vue"
import { ref, watch } from "vue"
import { Button } from "@/components/ui/button"
import { Field, FieldError, FieldLabel } from "@/components/ui/field"
import { Textarea } from "@/components/ui/textarea"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api } from "@/lib/api"
import { messageOf } from "@/lib/workspace"

// Cookies come from the browser that shows the UI: pasted, or read from a local file. The
// export goes straight to the service, which stores it privately; it is never shown again.
const props = defineProps<{ configured: boolean }>()
const emit = defineEmits<{ saved: [] }>()
const maxBytes = 512 * 1024

const mode = ref<"paste" | "file">("paste")
const pasted = ref("")
const fileName = ref("")
let fileContent = ""
const fileInput = ref<HTMLInputElement>()
const error = ref("")
const saving = ref(false)

watch(mode, () => { error.value = "" })

function clean(text: string) {
  return text.replace(/^\uFEFF/, "").trimStart()
}

function problem(text: string) {
  if (!text) return m.cookiesMissing
  if (new Blob([text]).size > maxBytes) return m.cookiesTooLarge
  if (!text.startsWith("# Netscape HTTP Cookie File") && !text.startsWith("# HTTP Cookie File")) return m.cookiesFormat
  return ""
}

async function pick(event: Event) {
  const file = (event.target as HTMLInputElement).files?.[0]
  fileContent = ""
  fileName.value = ""
  error.value = ""
  if (!file) return
  if (file.size > maxBytes) {
    error.value = m.cookiesTooLarge
    return
  }
  fileName.value = file.name
  fileContent = clean(await file.text())
  error.value = problem(fileContent)
}

async function save() {
  const content = mode.value === "paste" ? clean(pasted.value) : fileContent
  error.value = problem(content)
  if (error.value) return
  saving.value = true
  try {
    await api.saveCookies(content)
    pasted.value = ""
    fileContent = ""
    fileName.value = ""
    if (fileInput.value) fileInput.value.value = ""
    emit("saved")
  } catch (failure) {
    error.value = messageOf(failure)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <form class="cookie-form" novalidate @submit.prevent="save">
    <ToggleGroup :model-value="mode" type="single" variant="outline" :aria-label="m.cookieSource"
      @update:model-value="value => { if (value === 'paste' || value === 'file') mode = value }">
      <ToggleGroupItem value="paste">{{ m.pasteCookies }}</ToggleGroupItem>
      <ToggleGroupItem value="file">{{ m.cookieFile }}</ToggleGroupItem>
    </ToggleGroup>
    <Field v-if="mode === 'paste'" :data-invalid="error ? true : undefined" class="w-[min(100%,32rem)]">
      <FieldLabel for="cookie-text">{{ m.cookieExport }}</FieldLabel>
      <Textarea id="cookie-text" v-model="pasted" name="cookie-text" autocomplete="off" :spellcheck="false"
        placeholder="# Netscape HTTP Cookie File" :aria-invalid="!!error" :aria-describedby="error ? 'cookie-error' : undefined" />
    </Field>
    <div v-else class="file-choice">
      <input id="cookie-file" ref="fileInput" type="file" accept=".txt,text/plain" class="sr-only" tabindex="-1"
        :aria-describedby="error ? 'cookie-error' : undefined" @change="pick" />
      <Button type="button" variant="outline" @click="fileInput?.click()"><FileUp aria-hidden="true" /> {{ m.chooseCookieFile }}</Button>
      <span>{{ fileName || m.noFileChosen }}</span>
    </div>
    <FieldError v-if="error" id="cookie-error" role="alert">{{ error }}</FieldError>
    <Button type="submit" :disabled="saving">{{ saving ? m.saving : props.configured ? m.replaceCookies : m.saveCookies }}</Button>
  </form>
</template>
