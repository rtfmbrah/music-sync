<script setup lang="ts">
import { m } from "@/lib/i18n"
import { ChevronRight, CornerLeftUp, Folder, FolderOpen } from "@lucide/vue"
import { computed, nextTick, ref } from "vue"
import { Button } from "@/components/ui/button"
import LoadingState from "@/components/LoadingState.vue"
import { FieldError } from "@/components/ui/field"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { api, type FolderListing } from "@/lib/api"
import { messageOf } from "@/lib/workspace"

// A path field with a browser for the folders of the machine that runs Music Sync. The typed
// path stays the value, so a folder that does not exist yet can still be entered.
const path = defineModel<string>({ required: true })
const props = defineProps<{ id: string; name: string; invalid?: boolean; describedby?: string; disabled?: boolean }>()

const open = ref(false)
const listing = ref<FolderListing>()
const loading = ref(false)
const error = ref("")
const showHidden = ref(false)
const list = ref<HTMLElement>()
const folders = computed(() => listing.value?.folders.filter(folder => showHidden.value || !folder.hidden) ?? [])
const hasHidden = computed(() => listing.value?.folders.some(folder => folder.hidden) ?? false)
const crumbs = computed(() => {
  const parts = listing.value?.path.split("/").filter(Boolean) ?? []
  return [{ name: "/", path: "/" }, ...parts.map((name, index) => ({ name, path: `/${parts.slice(0, index + 1).join("/")}` }))]
})

async function browse(target: string, keepFocus = false) {
  loading.value = true
  error.value = ""
  try {
    listing.value = await api.folders(target)
    await nextTick()
    list.value?.scrollTo({ top: 0 })
    // The clicked row is gone after the listing changes; keep keyboard users in the list.
    if (keepFocus)
      (list.value?.querySelector<HTMLElement>(".folder-row") ?? list.value)?.focus()
  } catch (problem) {
    error.value = messageOf(problem)
  } finally {
    loading.value = false
  }
}

// Arrow keys, Home and End move between folders like in a file manager.
function step(event: KeyboardEvent) {
  const rows = [...(list.value?.querySelectorAll<HTMLElement>(".folder-row") ?? [])]
  const index = rows.indexOf(document.activeElement as HTMLElement)
  const target = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: rows.length - 1 }[event.key]
  if (index < 0 || target === undefined) return
  event.preventDefault()
  rows[Math.max(0, Math.min(rows.length - 1, target))]?.focus()
}

function start() {
  open.value = true
  const typed = path.value.trim()
  void browse(typed.startsWith("/") ? typed : "/")
}

function choose() {
  if (listing.value)
    path.value = listing.value.path
  open.value = false
}
</script>

<template>
  <div class="folder-picker">
    <Input :id="props.id" v-model="path" :name="props.name" autocomplete="off" placeholder="/srv/music" :spellcheck="false"
      :disabled="disabled" :aria-invalid="invalid || undefined" :aria-describedby="describedby" />
    <Button type="button" variant="outline" :disabled="disabled" @click="start">
      <FolderOpen aria-hidden="true" /> {{ m.browse }}
    </Button>
  </div>

  <Dialog v-model:open="open">
    <DialogContent class="max-h-[calc(100dvh-2rem)] overflow-y-auto">
      <DialogHeader>
        <DialogTitle>{{ m.chooseFolder }}</DialogTitle>
        <DialogDescription>{{ m.chooseFolderDescription }}</DialogDescription>
      </DialogHeader>
      <nav v-if="listing" class="folder-crumbs" :aria-label="m.folderPath">
        <template v-for="(crumb, index) in crumbs" :key="crumb.path">
          <ChevronRight v-if="index > 1" :size="14" aria-hidden="true" />
          <span v-if="index === crumbs.length - 1" aria-current="location">{{ crumb.name }}</span>
          <button v-else type="button" @click="browse(crumb.path, true)">{{ crumb.name }}</button>
        </template>
      </nav>
      <FieldError v-if="error">{{ error }}</FieldError>
      <div ref="list" class="folder-list" tabindex="-1" :aria-busy="loading">
        <LoadingState v-if="!listing && loading" kind="lines" :count="5" :label="m.foldersLoading" class="folder-list-state" />
        <p v-else-if="!listing" class="folder-list-state"></p>
        <ul v-else :aria-label="m.subfoldersOf(listing.path)" @keydown="step">
          <li v-if="listing.parent">
            <button type="button" class="folder-row" @click="browse(listing.parent, true)">
              <CornerLeftUp :size="16" aria-hidden="true" /><span>{{ m.parentFolder }}</span>
            </button>
          </li>
          <li v-for="folder in folders" :key="folder.path">
            <button type="button" class="folder-row" @click="browse(folder.path, true)">
              <Folder :size="16" aria-hidden="true" /><span>{{ folder.name }}</span><ChevronRight :size="16" aria-hidden="true" />
            </button>
          </li>
          <li v-if="!folders.length" class="folder-list-state">{{ m.noSubfolders }}</li>
        </ul>
        <p v-if="listing?.truncated" class="folder-list-state">{{ m.foldersTruncated }}</p>
      </div>
      <label v-if="hasHidden" class="checkbox-label"><input v-model="showHidden" type="checkbox" /> {{ m.showHiddenFolders }}</label>
      <DialogFooter>
        <Button type="button" variant="outline" @click="open = false">{{ m.cancel }}</Button>
        <Button type="button" :disabled="!listing || loading" @click="choose">{{ m.useFolder }}</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
