<script setup lang="ts">
import { m } from "@/lib/i18n"
import { computed, nextTick, ref, shallowRef, watch } from "vue"
import { DialogClose, DialogContent, DialogDescription, DialogPortal, DialogRoot, DialogTitle } from "reka-ui"
import { BookOpenText, FileUp, Pause, PencilLine, Play, Timer, X } from "@lucide/vue"
import CoverArt from "@/components/CoverArt.vue"
import LoadingState from "@/components/LoadingState.vue"
import PageNotice from "@/components/PageNotice.vue"
import DialogOverlay from "@/components/ui/dialog/DialogOverlay.vue"
import { Button } from "@/components/ui/button"
import { FieldError } from "@/components/ui/field"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api } from "@/lib/api"
import { clockTime, closeLyrics, lineAt, lyricsPanel, parseLyrics, stampLine } from "@/lib/lyrics"
import { current, player, playFrom, toggle } from "@/lib/player"
import { glide } from "@/lib/scroll"
import { messageOf, useWorkspace } from "@/lib/workspace"

const { status, report, refresh } = useWorkspace()
const asset = computed(() => status.value?.assets.find(item => item.id === lyricsPanel.id))
/** The track on show; it stays while the panel slides away after closing. */
const shown = ref(asset.value)
watch(asset, (value) => { if (value) shown.value = value })
const mode = ref<"read" | "edit">("read")
const draft = ref("")
const saving = ref(false)
const error = ref("")
/** What the user asked for while the draft has changes: closing, or reading. */
const confirmDiscard = ref<"close" | "read" | null>(null)
const editor = ref<HTMLTextAreaElement>()
const fileInput = ref<HTMLInputElement>()
const lineElements = ref<HTMLElement[]>([])

/** The stored lyrics, fetched when the panel opens; the status only says whether there are any. */
const saved = shallowRef("")
const fetching = shallowRef<"loading" | "ready" | "failed">("ready")
const parsed = computed(() => parseLyrics(saved.value))
const dirty = computed(() => mode.value === "edit" && draft.value.trimEnd() !== saved.value.trimEnd())
const isCurrent = computed(() => !!asset.value && current.value?.id === asset.value.id)
const active = computed(() => isCurrent.value && parsed.value.synced ? lineAt(parsed.value.lines, player.time) : -1)
const open = computed({
  get: () => !!asset.value,
  set: (value) => { if (!value) requestClose() },
})

watch(() => lyricsPanel.id, (id) => {
  error.value = ""
  confirmDiscard.value = null
  mode.value = "read"
  if (id) void fetchLyrics(id)
})

async function fetchLyrics(id: string) {
  saved.value = ""
  fetching.value = "loading"
  try {
    const { lyrics } = await api.lyrics(id)
    if (lyricsPanel.id !== id) return
    saved.value = lyrics ?? ""
    fetching.value = "ready"
    if (lyricsPanel.edit) startEdit()
  } catch {
    if (lyricsPanel.id === id) fetching.value = "failed"
  }
}

function startEdit() {
  draft.value = saved.value
  mode.value = "edit"
  confirmDiscard.value = null
  void nextTick(() => editor.value?.focus())
}

function setMode(value: unknown) {
  if (value === "edit" && mode.value !== "edit") startEdit()
  else if (value === "read" && mode.value === "edit") {
    if (dirty.value) confirmDiscard.value = "read"
    else mode.value = "read"
  }
}

function requestClose() {
  if (dirty.value) confirmDiscard.value = "close"
  else closeLyrics()
}

function discard() {
  const close = confirmDiscard.value === "close"
  confirmDiscard.value = null
  mode.value = "read"
  if (close) closeLyrics()
}

// Synced lyrics follow the song, unless the user scrolled the list in the last few seconds.
let followPausedUntil = 0
function pauseFollow() { followPausedUntil = Date.now() + 4000 }
// The line being sung settles a third of the way down, so the next lines stay in view.
watch(active, async (index) => {
  if (index < 0 || mode.value !== "read" || Date.now() < followPausedUntil) return
  await nextTick()
  const line = lineElements.value[index]
  const box = line?.closest<HTMLElement>(".lyrics-body")
  if (!line || !box) return
  const offset = line.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop
  glide(box, Math.max(0, offset - box.clientHeight / 3 + line.offsetHeight / 2))
})

function playLine(seconds: number | null) {
  if (asset.value && seconds != null) {
    followPausedUntil = 0
    playFrom(asset.value, seconds)
  }
}

function playPause() {
  if (!asset.value) return
  if (isCurrent.value) toggle()
  else playFrom(asset.value, 0)
}

/** Stamps the line under the caret with the playing time and moves on to the next line. */
function setTime() {
  const area = editor.value
  if (!area || !isCurrent.value) return
  const next = stampLine(draft.value, area.selectionStart, player.time)
  draft.value = next.text
  void nextTick(() => {
    area.focus()
    area.setSelectionRange(next.caret, next.caret)
  })
}

/** Lyrics files from the computer: .lrc with times, or plain text. */
const FILE_LIMIT = 64 * 1024

async function loadFile(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ""
  if (!file) return
  error.value = ""
  if (file.size > FILE_LIMIT) {
    error.value = m.lyricsFileTooLarge
    return
  }
  const text = (await file.text()).replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n")
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u0008\u000B-\u001F\u007F]/.test(text)) {
    error.value = m.lyricsFileNotText
    return
  }
  if (mode.value !== "edit") startEdit()
  draft.value = text.trimEnd()
  void nextTick(() => editor.value?.focus())
}

async function save() {
  if (!asset.value) return
  if (!dirty.value) {
    mode.value = "read"
    return
  }
  saving.value = true
  error.value = ""
  try {
    await api.saveMetadata(asset.value.id, { lyrics: draft.value.trimEnd() })
    saved.value = draft.value.trimEnd()
    await refresh()
    report(m.lyricsSaved)
    mode.value = "read"
  } catch (problem) {
    error.value = messageOf(problem)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <DialogRoot v-model:open="open">
    <DialogPortal>
      <DialogOverlay />
      <DialogContent v-if="shown" class="lyrics-sheet" @escape-key-down="event => { if (dirty) { event.preventDefault(); confirmDiscard = 'close' } }">
        <header class="lyrics-head">
          <CoverArt :url="shown.cover_url" kind="track" size="row" />
          <div class="record-main">
            <DialogTitle class="record-title">{{ shown.title }}</DialogTitle>
            <DialogDescription class="record-meta">{{ shown.artist || m.unknownArtist }}</DialogDescription>
          </div>
          <DialogClose as-child>
            <Button variant="ghost" size="icon" :aria-label="m.close" :title="m.close"><X aria-hidden="true" /></Button>
          </DialogClose>
        </header>

        <div class="lyrics-tools">
          <ToggleGroup :model-value="mode" variant="outline" type="single" :aria-label="m.lyricsMode" :disabled="fetching !== 'ready'"
            @update:model-value="setMode">
            <ToggleGroupItem value="read" :aria-label="m.readLyrics"><BookOpenText aria-hidden="true" /> {{ m.readLyrics }}</ToggleGroupItem>
            <ToggleGroupItem value="edit" :aria-label="m.editLyrics"><PencilLine aria-hidden="true" /> {{ m.editLyrics }}</ToggleGroupItem>
          </ToggleGroup>
          <Button v-if="mode === 'edit'" variant="ghost" @click="fileInput?.click()">
            <FileUp aria-hidden="true" /> {{ m.openLyricsFile }}
          </Button>
          <input ref="fileInput" type="file" class="sr-only" tabindex="-1" aria-hidden="true" accept=".lrc,.txt,text/plain" @change="loadFile">
        </div>

        <div v-if="mode === 'read'" class="lyrics-body" @wheel.passive="pauseFollow" @touchmove.passive="pauseFollow">
          <LoadingState v-if="fetching === 'loading'" kind="lines" :count="10" :label="m.lyricsLoading" />
          <PageNotice v-else-if="fetching === 'failed'" tone="error">{{ m.lyricsLoadFailed }}
            <template #action><Button variant="outline" size="sm" @click="shown && fetchLyrics(shown.id)">{{ m.retry }}</Button></template>
          </PageNotice>
          <ol v-else-if="parsed.lines.length" class="lyric-lines" :data-synced="parsed.synced">
            <li v-for="(line, index) in parsed.lines" :key="index" ref="lineElements">
              <button v-if="line.time != null" type="button" class="lyric-line" :aria-current="index === active ? 'true' : undefined"
                :title="m.playFrom(clockTime(line.time))" @click="playLine(line.time)">
                <span class="lyric-time">{{ clockTime(line.time) }}</span>
                <span class="lyric-text">{{ line.text || "♪" }}</span>
              </button>
              <p v-else-if="parsed.synced" class="lyric-line" data-untimed="true">
                <span class="lyric-time" aria-hidden="true"></span><span class="lyric-text">{{ line.text }}</span>
              </p>
              <p v-else class="lyric-line" :data-blank="!line.text">{{ line.text }}</p>
            </li>
          </ol>
          <div v-else class="lyrics-empty">
            <p class="font-semibold">{{ m.noLyrics }}</p>
            <div class="lyrics-empty-actions">
              <Button variant="outline" @click="startEdit"><PencilLine aria-hidden="true" /> {{ m.writeLyrics }}</Button>
              <Button variant="ghost" @click="fileInput?.click()"><FileUp aria-hidden="true" /> {{ m.openLyricsFile }}</Button>
            </div>
          </div>
        </div>

        <div v-else class="lyrics-body lyrics-edit">
          <label class="sr-only" for="lyrics-editor">{{ m.lyrics }}</label>
          <textarea id="lyrics-editor" ref="editor" v-model="draft" class="lyrics-editor" spellcheck="false" autocomplete="off"
            :placeholder="m.lyricsPlaceholder" @keydown.alt.enter.prevent="setTime" />
        </div>

        <footer v-if="error || confirmDiscard || mode === 'edit'" class="lyrics-foot">
          <FieldError v-if="error">{{ error }}</FieldError>
          <div v-if="confirmDiscard" class="lyrics-discard" role="alert">
            <span>{{ m.discardLyrics }}</span>
            <Button variant="ghost" @click="confirmDiscard = null">{{ m.keepEditing }}</Button>
            <Button variant="destructive" @click="discard">{{ m.discard }}</Button>
          </div>
          <div v-else-if="mode === 'edit'" class="lyrics-actions">
            <Button variant="ghost" size="icon" :aria-label="isCurrent && player.playing ? m.pause : m.play" :title="isCurrent && player.playing ? m.pause : m.play" @click="playPause">
              <Pause v-if="isCurrent && player.playing" aria-hidden="true" /><Play v-else aria-hidden="true" />
            </Button>
            <span class="lyrics-clock" aria-live="off">{{ clockTime(isCurrent ? player.time : 0) }}</span>
            <Button variant="outline" :disabled="!isCurrent" aria-keyshortcuts="Alt+Enter" :title="m.setTimeShortcut" @click="setTime">
              <Timer aria-hidden="true" /> {{ m.setTime }}
            </Button>
            <span v-if="!isCurrent" class="busy-hint">{{ m.setTimeHint }}</span>
            <span class="lyrics-spacer"></span>
            <Button :disabled="saving" @click="save">{{ saving ? m.saving : m.saveLyrics }}</Button>
          </div>
        </footer>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
