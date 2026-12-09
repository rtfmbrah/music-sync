<script setup lang="ts">
import { m } from "@/lib/i18n"
import { useForm } from "vee-validate"
import { ref, watch } from "vue"
import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api, type Source } from "@/lib/api"
import { sourceError } from "@/lib/format"
import { messageOf } from "@/lib/workspace"

const open = defineModel<boolean>("open", { required: true })
const props = defineProps<{ source?: Source }>()
const emit = defineEmits<{ saved: [] }>()
const error = ref("")
let returnFocus: HTMLElement | null = null

interface FormValues { kind: Source["kind"]; url: string; name: string }
const { errors, values, defineField, handleSubmit, resetForm, setFieldValue, isSubmitting } = useForm<FormValues>({
  initialValues: { kind: "playlist", url: "", name: "" },
  validationSchema: { url: (value: string) => sourceError(value, values.kind) },
})
const [url, urlAttributes] = defineField("url")
const [name, nameAttributes] = defineField("name")

watch(open, (value) => {
  if (value) {
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    error.value = ""
    resetForm({ values: { kind: props.source?.kind ?? "playlist", url: props.source?.url ?? "", name: props.source?.name ?? "" } })
  }
})

function restoreFocus(event: Event) {
  if (returnFocus?.isConnected) {
    event.preventDefault()
    returnFocus.focus()
  }
}

function setOpen(value: boolean) {
  if (!isSubmitting.value)
    open.value = value
}

const submit = handleSubmit(async (form) => {
  error.value = ""
  try {
    await api.saveSource({ kind: form.kind, url: form.url.trim(), name: form.name.trim() || null }, props.source?.id)
    open.value = false
    emit("saved")
  } catch (problem) {
    error.value = messageOf(problem)
  }
}, () => document.getElementById("source-url")?.focus())
</script>

<template>
  <Dialog :open="open" @update:open="setOpen">
    <DialogContent class="max-h-[calc(100dvh-2rem)] overflow-y-auto" :aria-describedby="undefined" @close-auto-focus="restoreFocus">
      <DialogHeader>
        <DialogTitle>{{ source ? m.editSource : m.addSource }}</DialogTitle>
      </DialogHeader>
      <form class="flex flex-col gap-5" novalidate @submit="submit">
        <FieldGroup>
          <Field>
            <FieldLabel id="source-kind">{{ m.sourceKind }}</FieldLabel>
            <ToggleGroup :model-value="values.kind" type="single" variant="outline" aria-labelledby="source-kind"
              @update:model-value="kind => { if (kind === 'playlist' || kind === 'track') setFieldValue('kind', kind) }">
              <ToggleGroupItem value="playlist" :aria-label="m.playlist">{{ m.playlist }}</ToggleGroupItem>
              <ToggleGroupItem value="track" :aria-label="m.singleTrack">{{ m.singleTrack }}</ToggleGroupItem>
            </ToggleGroup>
          </Field>
          <Field :data-invalid="errors.url ? true : undefined">
            <FieldLabel for="source-url">{{ m.youtubeUrl }}</FieldLabel>
            <Input id="source-url" v-model="url" name="youtube-url" v-bind="urlAttributes" type="url" autocomplete="off"
              :spellcheck="false" placeholder="https://music.youtube.com/…" required
              :aria-invalid="!!errors.url" :aria-describedby="errors.url ? 'source-url-error' : undefined" />
            <FieldError v-if="errors.url" id="source-url-error">{{ errors.url }}</FieldError>
          </Field>
          <Field>
            <FieldLabel for="source-name">{{ m.optionalName }}</FieldLabel>
            <Input id="source-name" v-model="name" v-bind="nameAttributes" name="name" autocomplete="off" />
          </Field>
        </FieldGroup>
        <p v-if="error" class="text-destructive" role="alert">{{ error }}</p>
        <DialogFooter>
          <Button type="button" variant="outline" :disabled="isSubmitting" @click="setOpen(false)">{{ m.cancel }}</Button>
          <Button type="submit" :disabled="isSubmitting">{{ isSubmitting ? m.saving : source ? m.save : m.addSource }}</Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
