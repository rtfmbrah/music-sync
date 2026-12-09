<script setup lang="ts">
import { locale, m } from "@/lib/i18n"
import { ChevronRight, Disc3, FolderTree } from "@lucide/vue"
import { computed, ref } from "vue"
import FolderItems from "@/components/FolderItems.vue"
import LibraryItem from "@/components/LibraryItem.vue"
import MetadataDialog from "@/components/MetadataDialog.vue"
import CoverArt from "@/components/CoverArt.vue"
import EmptyState from "@/components/EmptyState.vue"
import PageHeader from "@/components/PageHeader.vue"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import type { Asset } from "@/lib/api"
import { albumList, folderTree } from "@/lib/library"
import { useWorkspace } from "@/lib/workspace"

const { status, loading, error, refresh, report } = useWorkspace()
const view = ref<"albums" | "tree">("albums")
const query = ref("")
const editing = ref<Asset>()
const editOpen = ref(false)
const filtered = computed(() => {
  const entries = status.value?.assets ?? []
  const term = query.value.trim().toLocaleLowerCase(locale)
  return term ? entries.filter(asset => [asset.title, asset.artist, asset.album, asset.path]
    .some(field => field?.toLocaleLowerCase(locale).includes(term))) : entries
})
const albums = computed(() => albumList(filtered.value))
const tree = computed(() => folderTree(filtered.value))

function edit(asset: Asset) {
  editing.value = asset
  editOpen.value = true
}
</script>

<template>
  <PageHeader :title="m.library">
    <p v-if="status" class="source-summary">{{ m.librarySize(status.tracks, status.albums) }}</p>
  </PageHeader>
  <p v-if="loading" class="muted-state" role="status">{{ m.libraryLoading }}</p>
  <template v-else-if="status">
    <div v-if="status.assets.length" class="library-tools">
      <FieldGroup class="library-search"><Field>
        <FieldLabel class="sr-only" for="library-search">{{ m.librarySearch }}</FieldLabel>
        <Input id="library-search" v-model="query" type="search" name="search" autocomplete="off" :placeholder="m.librarySearchPlaceholder" />
      </Field></FieldGroup>
      <ToggleGroup :model-value="view" variant="outline" type="single" :aria-label="m.libraryView"
        @update:model-value="value => { if (value === 'albums' || value === 'tree') view = value }">
        <ToggleGroupItem value="albums" :aria-label="m.albums"><Disc3 aria-hidden="true" /> {{ m.albums }}</ToggleGroupItem>
        <ToggleGroupItem value="tree" :aria-label="m.folders"><FolderTree aria-hidden="true" /> {{ m.folders }}</ToggleGroupItem>
      </ToggleGroup>
    </div>

    <EmptyState v-if="!filtered.length && !error" :title="status.assets.length ? m.noMatches : m.emptyLibrary"
      :description="status.assets.length ? m.tryAnotherSearch : undefined" />
    <div v-else-if="view === 'albums'" class="album-list">
      <details v-for="[album, assets] in albums" :key="album" class="album" :open="albums.length === 1">
        <summary>
          <ChevronRight class="folder-chevron" :size="16" aria-hidden="true" />
          <CoverArt :url="assets.find(asset => asset.cover_url)?.cover_url" kind="album" />
          <strong class="wrap-anywhere">{{ album }}</strong><span>{{ m.trackCount(assets.length) }}</span>
        </summary>
        <ul><LibraryItem v-for="asset in assets" :key="asset.id" :asset="asset" :queue="assets" @edit="edit" /></ul>
      </details>
    </div>
    <div v-else class="folder-tree"><FolderItems :folder="tree" @edit="edit" /></div>
  </template>

  <MetadataDialog v-model:open="editOpen" :asset="editing" @saved="report(m.metadataSaved); refresh()" />
</template>
