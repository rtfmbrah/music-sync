<script setup lang="ts">
import { m } from "@/lib/i18n"
import { useForm } from "vee-validate"
import { computed, nextTick, ref, shallowRef, useTemplateRef, watch } from "vue"
import { ImageUp, MicVocal } from "@lucide/vue"
import CoverArt from "@/components/CoverArt.vue"
import ImageInput from "@/components/ImageInput.vue"
import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { api, tagFields, type Asset, type TagField } from "@/lib/api"
import { lyricsSummary, openLyrics } from "@/lib/lyrics"
import { messageOf } from "@/lib/workspace"

const open = defineModel<boolean>("open", { required: true })
const props = defineProps<{ asset?: Asset }>()
const emit = defineEmits<{ saved: [], coverSaved: [] }>()
const error = ref("")
const picker = useTemplateRef<InstanceType<typeof ImageInput>>("picker")
const coverBusy = ref(false)
/** The cover shown here; a new one replaces it at once, before the library reloads. */
const coverUrl = ref<string | null>()

// The chosen image is embedded in the file at once, apart from the tags.
async function changeCover(file: File) {
  const id = props.asset?.id
  if (!id) return
  coverBusy.value = true
  error.value = ""
  try {
    await api.setTrackCover(id, file)
    if (props.asset?.id === id) coverUrl.value = `/api/library/${encodeURIComponent(id)}/cover?v=${Date.now()}`
    emit("coverSaved")
  } catch (problem) {
    error.value = messageOf(problem)
  } finally {
    coverBusy.value = false
  }
}
let returnFocus: HTMLElement | null = null
const names: Record<TagField, string> = { title: m.title, artist: m.artist, album: m.album, genre: m.genre }

type Fields = Record<TagField, string>
const empty: Fields = { title: "", artist: "", album: "", genre: "" }
const { errors, defineField, handleSubmit, resetForm, isSubmitting, meta } = useForm<Fields>({
  initialValues: empty,
  validationSchema: { title: (value: string) => !!value.trim() || m.enterTitle },
})
const fields = tagFields.map((key) => {
  const [value, attributes] = defineField(key)
  return { key, value, attributes }
})
/** The track's lyrics, fetched when the dialog opens: text, null for none, or the state of the request. */
const lyrics = shallowRef<string | null | "loading" | "failed">("loading")
const lyricsText = computed(() => {
  if (lyrics.value === "loading") return m.lyricsLoading
  if (lyrics.value === "failed") return m.lyricsLoadFailed
  const { lines, synced } = lyricsSummary(lyrics.value)
  return lines ? m.lyricsLines(lines, synced) : m.noLyrics
})

async function fetchLyrics(id: string) {
  lyrics.value = "loading"
  try {
    const { lyrics: text } = await api.lyrics(id)
    if (props.asset?.id === id) lyrics.value = text
  } catch {
    if (props.asset?.id === id) lyrics.value = "failed"
  }
}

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
    coverUrl.value = props.asset?.cover_url
    const values: Fields = { ...empty }
    for (const field of tagFields)
      values[field] = props.asset?.[field] ?? ""
    resetForm({ values })
    if (props.asset) void fetchLyrics(props.asset.id)
  }
})

function restoreFocus(event: Event) {
  if (returnFocus?.isConnected) {
    event.preventDefault()
    returnFocus.focus()
  }
}

function setOpen(value: boolean) {
  if (!isSubmitting.value && !coverBusy.value)
    open.value = value
}

const submit = handleSubmit(async (form) => {
  const asset = props.asset
  if (!asset)
    return
  const changed: Partial<Fields> = {}
  for (const field of tagFields) {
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
          <Field v-for="field in fields" :key="field.key" :data-invalid="errors[field.key] ? true : undefined">
            <FieldLabel :for="`metadata-${field.key}`">{{ names[field.key] }}</FieldLabel>
            <Input :id="`metadata-${field.key}`" v-model="field.value.value" v-bind="field.attributes.value" :name="field.key"
              autocomplete="off" :required="field.key === 'title'" :aria-invalid="!!errors[field.key]" />
            <FieldError v-if="errors[field.key]">{{ errors[field.key] }}</FieldError>
          </Field>
          <Field>
            <FieldLabel as="span">{{ m.cover }}</FieldLabel>
            <div class="cover-field">
              <CoverArt :url="coverUrl" kind="track" size="header" />
              <Button type="button" variant="outline" size="sm" :disabled="coverBusy" @click="picker?.open()">
                <ImageUp aria-hidden="true" /> {{ coverBusy ? m.savingCover : m.chooseImage }}
              </Button>
              <ImageInput ref="picker" @pick="changeCover" @invalid="error = $event" />
            </div>
          </Field>
          <Field>
            <FieldLabel as="span">{{ m.lyrics }}</FieldLabel>
            <div class="lyrics-field">
              <span class="text-muted-foreground">{{ lyricsText }}</span>
              <Button type="button" variant="outline" size="sm" :disabled="meta.dirty" @click="editLyrics">
                <MicVocal aria-hidden="true" /> {{ asset?.has_lyrics ? m.editLyricsLong : m.writeLyrics }}
              </Button>
              <span v-if="meta.dirty" class="busy-hint">{{ m.saveTagsFirst }}</span>
            </div>
          </Field>
        </FieldGroup>
        <FieldError v-if="error">{{ error }}</FieldError>
        <DialogFooter>
          <Button type="button" variant="outline" :disabled="isSubmitting" @click="setOpen(false)">{{ m.cancel }}</Button>
          <Button type="submit" :disabled="isSubmitting">{{ isSubmitting ? m.saving : m.save }}</Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
