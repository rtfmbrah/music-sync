<script setup lang="ts">
import { m } from "@/lib/i18n"
import { useForm } from "vee-validate"
import { computed, nextTick, ref, watch } from "vue"
import { MicVocal } from "@lucide/vue"
import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { api, metadataFields, type Asset, type MetadataField } from "@/lib/api"
import { lyricsSummary, openLyrics } from "@/lib/lyrics"
import { messageOf } from "@/lib/workspace"

const open = defineModel<boolean>("open", { required: true })
const props = defineProps<{ asset?: Asset }>()
const emit = defineEmits<{ saved: [] }>()
const error = ref("")
let returnFocus: HTMLElement | null = null
const names: Record<MetadataField, string> = { title: m.title, artist: m.artist, album: m.album, genre: m.genre, lyrics: m.lyrics }

type Fields = Record<MetadataField, string>
const empty: Fields = { title: "", artist: "", album: "", genre: "", lyrics: "" }
const { errors, defineField, handleSubmit, resetForm, isSubmitting, meta } = useForm<Fields>({
  initialValues: empty,
  validationSchema: { title: (value: string) => !!value.trim() || m.enterTitle },
})
const fields = metadataFields.map((key) => {
  const [value, attributes] = defineField(key)
  return { key, value, attributes }
})
const editable = computed(() => fields.filter(field => field.key !== "lyrics"))
const lyricsText = computed(() => {
  const { lines, synced } = lyricsSummary(props.asset?.lyrics)
  return lines ? m.lyricsLines(lines, synced) : m.noLyrics
})

// Long lyrics get their own panel, so this dialog stays short.
function editLyrics() {
  const id = props.asset?.id
  if (!id) return
  open.value = false
  void nextTick(() => openLyrics(id, true))
}

watch(open, (value) => {
  if (value) {
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    error.value = ""
    const values: Fields = { ...empty }
    for (const field of metadataFields)
      values[field] = props.asset?.[field] ?? ""
    resetForm({ values })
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
  const asset = props.asset
  if (!asset)
    return
  const changed: Partial<Fields> = {}
  for (const field of metadataFields) {
    const value = form[field].trim()
    if (value !== (asset[field] ?? "").trim())
      changed[field] = value
  }
  error.value = ""
  try {
    if (Object.keys(changed).length) {
      await api.saveMetadata(asset.id, changed)
      emit("saved")
    }
    open.value = false
  } catch (problem) {
    error.value = messageOf(problem)
  }
}, () => document.getElementById("metadata-title")?.focus())
</script>

<template>
  <Dialog :open="open" @update:open="setOpen">
    <DialogContent class="max-h-[calc(100dvh-2rem)] overflow-y-auto" :aria-describedby="undefined" @close-auto-focus="restoreFocus">
      <DialogHeader>
        <DialogTitle>{{ m.editMetadata }}</DialogTitle>
      </DialogHeader>
      <form class="flex flex-col gap-5" novalidate @submit="submit">
        <FieldGroup>
          <Field v-for="field in editable" :key="field.key" :data-invalid="errors[field.key] ? true : undefined">
            <FieldLabel :for="`metadata-${field.key}`">{{ names[field.key] }}</FieldLabel>
            <Input :id="`metadata-${field.key}`" v-model="field.value.value" v-bind="field.attributes.value" :name="field.key"
              autocomplete="off" :required="field.key === 'title'" :aria-invalid="!!errors[field.key]" />
            <FieldError v-if="errors[field.key]">{{ errors[field.key] }}</FieldError>
          </Field>
          <Field>
            <FieldLabel as="span">{{ m.lyrics }}</FieldLabel>
            <div class="lyrics-field">
              <span class="text-muted-foreground">{{ lyricsText }}</span>
              <Button type="button" variant="outline" size="sm" :disabled="meta.dirty" @click="editLyrics">
                <MicVocal aria-hidden="true" /> {{ asset?.lyrics ? m.editLyricsLong : m.writeLyrics }}
              </Button>
              <span v-if="meta.dirty" class="busy-hint">{{ m.saveTagsFirst }}</span>
            </div>
          </Field>
        </FieldGroup>
        <p v-if="error" class="text-destructive" role="alert">{{ error }}</p>
        <DialogFooter>
          <Button type="button" variant="outline" :disabled="isSubmitting" @click="setOpen(false)">{{ m.cancel }}</Button>
          <Button type="submit" :disabled="isSubmitting">{{ isSubmitting ? m.saving : m.save }}</Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
