<script setup lang="ts">
import { m } from "@/lib/i18n"
import { computed, nextTick, ref } from "vue"
import { FileUp, Replace } from "@lucide/vue"
import { Button } from "@/components/ui/button"
import { FieldError } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api, type Asset, type Candidate } from "@/lib/api"
import { trackLength } from "@/lib/format"
import { messageOf, useWorkspace } from "@/lib/workspace"

/** A replacement the owner picks for a missing track: a YouTube video, a library track or a file. */
const props = defineProps<{ trackId: string; title: string; disabled?: boolean }>()
/** The message to report once the replacement is chosen. */
const emit = defineEmits<{ replaced: [message: string] }>()

type Mode = "youtube" | "library" | "file"
const { status } = useWorkspace()
const shown = ref(false)
const mode = ref<Mode>("youtube")
const video = ref("")
const query = ref("")
const file = ref<File>()
const progress = ref<number | null>(null)
const busy = ref(false)
const error = ref("")
const input = ref<InstanceType<typeof Input>>()
const toggle = ref<InstanceType<typeof Button>>()
const fileInput = ref<HTMLInputElement>()
const field = `replace-${props.trackId}`
const shownMatches = 6

const words = (text: string) => text.toLocaleLowerCase().split(/\s+/).filter(Boolean)
const matches = computed(() => {
  const wanted = words(query.value)
  if (!wanted.length) return []
  return (status.value?.assets ?? []).filter(asset => {
    const text = `${asset.title} ${asset.artist ?? ""}`.toLocaleLowerCase()
    return wanted.every(word => text.includes(word))
  }).sort((a, b) => a.title.localeCompare(b.title))
})
const assetMeta = (asset: Asset) =>
  [asset.artist ?? "", asset.duration_secs ? trackLength(asset.duration_secs) : ""].filter(Boolean).join(", ")

function focusInput() {
  void nextTick(() => (input.value?.$el as HTMLInputElement | undefined)?.focus())
}

function show() {
  shown.value = true
  focusInput()
}

function hide() {
  shown.value = false
  video.value = ""
  query.value = ""
  file.value = undefined
  error.value = ""
  void nextTick(() => (toggle.value?.$el as HTMLButtonElement | undefined)?.focus())
}

function choose(value: unknown) {
  if (value !== "youtube" && value !== "library" && value !== "file") return
  mode.value = value
  error.value = ""
  if (value !== "file") focusInput()
}

async function decide(work: () => Promise<Candidate>, message: (title: string) => string) {
  error.value = ""
  busy.value = true
  try {
    const chosen = await work()
    hide()
    emit("replaced", message(chosen.title))
  } catch (problem) {
    error.value = messageOf(problem)
  } finally {
    busy.value = false
    progress.value = null
  }
}

function submit() {
  if (mode.value === "youtube") {
    if (!video.value.trim()) {
      error.value = m.videoRequired
      return
    }
    void decide(() => api.replaceTrack(props.trackId, video.value.trim()), () => m.replacementChosen)
  } else if (mode.value === "file") {
    const chosen = file.value
    if (!chosen) {
      error.value = m.fileRequired
      return
    }
    progress.value = 0
    void decide(() => api.uploadReplacement(props.trackId, chosen, share => { progress.value = share }), m.replacementInPlace)
  }
}

const useTrack = (asset: Asset) => decide(() => api.replaceFromLibrary(props.trackId, asset.id), m.replacementInPlace)

function pick(event: Event) {
  file.value = (event.target as HTMLInputElement).files?.[0]
  error.value = ""
}

const uploadLabel = computed(() => progress.value === null
  ? m.uploadFile
  : progress.value < 1 ? m.uploadingFile(Math.floor(progress.value * 100)) : m.addingFile)
</script>

<template>
  <Button v-if="!shown" ref="toggle" size="sm" variant="ghost" :disabled="disabled" :aria-label="m.useOtherVideoNamed(title)" @click="show">
    <Replace aria-hidden="true" /> {{ m.useOtherVideo }}
  </Button>
  <form v-else class="review-replace" novalidate @submit.prevent="submit" @keydown.esc.prevent="hide">
    <ToggleGroup :model-value="mode" type="single" variant="outline" size="sm" :disabled="busy" :aria-label="m.replacementFrom"
      class="review-replace-modes" @update:model-value="choose">
      <ToggleGroupItem value="youtube">{{ m.fromYouTube }}</ToggleGroupItem>
      <ToggleGroupItem value="library">{{ m.fromLibrary }}</ToggleGroupItem>
      <ToggleGroupItem value="file">{{ m.fromFile }}</ToggleGroupItem>
    </ToggleGroup>

    <template v-if="mode === 'youtube'">
      <label class="review-replace-label" :for="field">{{ m.ownReplacement }}</label>
      <div class="review-replace-row">
        <Input :id="field" ref="input" v-model="video" name="replacement-video" autocomplete="off" :spellcheck="false"
          :placeholder="m.ownReplacementPlaceholder" :disabled="busy || disabled"
          :aria-invalid="!!error" :aria-describedby="error ? `${field}-error` : undefined" />
        <Button type="submit" variant="outline" :disabled="busy || disabled">{{ busy ? m.savingVideo : m.useVideo }}</Button>
        <Button type="button" variant="ghost" :disabled="busy" @click="hide">{{ m.cancel }}</Button>
      </div>
    </template>

    <template v-else-if="mode === 'library'">
      <label class="review-replace-label" :for="field">{{ m.searchLibrary }}</label>
      <div class="review-replace-row review-replace-row-two">
        <Input :id="field" ref="input" v-model="query" type="search" name="replacement-search" autocomplete="off"
          :spellcheck="false" :placeholder="m.searchLibraryPlaceholder" :disabled="busy || disabled"
          :aria-describedby="error ? `${field}-error` : undefined" />
        <Button type="button" variant="ghost" :disabled="busy" @click="hide">{{ m.cancel }}</Button>
      </div>
      <ul v-if="matches.length" class="review-replace-results">
        <li v-for="asset in matches.slice(0, shownMatches)" :key="asset.id">
          <span class="record-main">
            <span class="record-title" :title="asset.title">{{ asset.title }}</span>
            <span v-if="assetMeta(asset)" class="record-meta">{{ assetMeta(asset) }}</span>
          </span>
          <Button type="button" size="sm" variant="outline" :disabled="busy || disabled"
            :aria-label="m.useNamed(asset.title)" @click="useTrack(asset)">{{ m.useThis }}</Button>
        </li>
      </ul>
      <p v-if="matches.length > shownMatches" class="review-replace-note">{{ m.moreLibraryMatches(matches.length - shownMatches) }}</p>
      <p v-else-if="query.trim() && !matches.length" class="review-replace-note">{{ m.noLibraryMatch }}</p>
    </template>

    <template v-else>
      <span class="review-replace-label">{{ m.audioFile }}</span>
      <div class="review-replace-row">
        <span class="file-choice">
          <input :id="field" ref="fileInput" type="file" accept="audio/*,.opus,.m4a,.mp3,.flac,.ogg,.aac,.wav,.webm,.mka"
            class="sr-only" tabindex="-1" :aria-describedby="error ? `${field}-error` : undefined" @change="pick" />
          <Button type="button" variant="outline" :disabled="busy || disabled" @click="fileInput?.click()">
            <FileUp aria-hidden="true" /> {{ m.chooseAudioFile }}
          </Button>
          <span>{{ file?.name ?? m.noFileChosen }}</span>
        </span>
        <Button type="submit" variant="outline" :disabled="busy || disabled">{{ uploadLabel }}</Button>
        <Button type="button" variant="ghost" :disabled="busy" @click="hide">{{ m.cancel }}</Button>
      </div>
    </template>
    <FieldError v-if="error" :id="`${field}-error`">{{ error }}</FieldError>
  </form>
</template>
