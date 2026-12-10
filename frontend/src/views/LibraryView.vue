<script setup lang="ts">
import { m } from "@/lib/i18n"
import { ChevronRight, Disc3, FolderTree, Music } from "@lucide/vue"
import { refDebounced, useStorage } from "@vueuse/core"
import { computed, ref, shallowRef } from "vue"
import { useRoute, useRouter } from "vue-router"
import FolderItems from "@/components/FolderItems.vue"
import LazyDetails from "@/components/LazyDetails.vue"
import LibraryItem from "@/components/LibraryItem.vue"
import LibraryTracks from "@/components/LibraryTracks.vue"
import LoadingState from "@/components/LoadingState.vue"
import MetadataDialog from "@/components/MetadataDialog.vue"
import CoverArt from "@/components/CoverArt.vue"
import EmptyState from "@/components/EmptyState.vue"
import PageHeader from "@/components/PageHeader.vue"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Skeleton } from "@/components/ui/skeleton"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import type { Asset } from "@/lib/api"
import { albumList, folderTree, search, searchIndex, trackSorts, type TrackSort } from "@/lib/library"
import { useProgressive } from "@/lib/progressive"
import { useWorkspace } from "@/lib/workspace"

const views = ["tracks", "albums", "tree"] as const
type View = (typeof views)[number]

const { status, loading, error, refresh, report } = useWorkspace()
const view = useStorage<View>("music-sync.library-view", "tracks")
const sort = useStorage<TrackSort>("music-sync.library-sort", "title")
const query = shallowRef("")
// Filtering waits for a pause in typing, so each key press stays instant.
const term = refDebounced(query, 150)
const editing = ref<Asset>()
// A track opened from a playlist shows in the track list, at the top, whatever was searched.
const route = useRoute()
const focus = typeof route.query.track === "string" ? route.query.track : undefined
if (focus) {
  view.value = "tracks"
  void useRouter().replace({ query: {} })
}
const editOpen = shallowRef(false)

const index = computed(() => searchIndex(status.value?.assets ?? []))
const filtered = computed(() => search(index.value, term.value))
// Only the chosen view builds its groups.
const albums = computed(() => view.value === "albums" ? albumList(filtered.value) : [])
const tree = computed(() => view.value === "tree" ? folderTree(filtered.value) : null)
const shownAlbums = useProgressive(() => albums.value)

function setView(value: unknown) {
  if (views.includes(value as View)) view.value = value as View
}

function setSort(value: unknown) {
  if (trackSorts.includes(value as TrackSort)) sort.value = value as TrackSort
}

function edit(asset: Asset) {
  editing.value = asset
  editOpen.value = true
}
</script>

<template>
  <PageHeader :title="m.library">
    <p v-if="status" class="source-summary">{{ m.librarySize(status.tracks, status.albums) }}</p>
    <p v-else-if="loading" class="source-summary"><Skeleton /></p>
  </PageHeader>
  <div v-if="loading || status?.assets.length" class="library-tools">
    <FieldGroup class="library-search"><Field>
      <FieldLabel class="sr-only" for="library-search">{{ m.librarySearch }}</FieldLabel>
      <Input id="library-search" v-model="query" type="search" name="search" autocomplete="off" :placeholder="m.librarySearchPlaceholder" />
    </Field></FieldGroup>
    <div class="library-tools-end">
      <div v-if="view === 'tracks'" class="library-sort">
        <span id="library-sort-label">{{ m.sortBy }}</span>
        <Select :model-value="sort" name="sort" @update:model-value="setSort">
          <SelectTrigger aria-labelledby="library-sort-label"><SelectValue /></SelectTrigger>
          <SelectContent align="end">
            <SelectItem value="title">{{ m.title }}</SelectItem>
            <SelectItem value="artist">{{ m.artist }}</SelectItem>
            <SelectItem value="album">{{ m.album }}</SelectItem>
          </SelectContent>
        </Select>
      </div>
      <ToggleGroup :model-value="view" variant="outline" type="single" class="library-view-switch" :aria-label="m.libraryView" @update:model-value="setView">
        <ToggleGroupItem value="tracks" :aria-label="m.tracks"><Music aria-hidden="true" /> <span class="view-label">{{ m.tracks }}</span></ToggleGroupItem>
        <ToggleGroupItem value="albums" :aria-label="m.albums"><Disc3 aria-hidden="true" /> <span class="view-label">{{ m.albums }}</span></ToggleGroupItem>
        <ToggleGroupItem value="tree" :aria-label="m.folders"><FolderTree aria-hidden="true" /> <span class="view-label">{{ m.folders }}</span></ToggleGroupItem>
      </ToggleGroup>
    </div>
  </div>

  <LoadingState v-if="loading" :label="m.libraryLoading" :count="8" />
  <template v-else-if="status">
    <EmptyState v-if="!filtered.length && !error" :title="status.assets.length ? m.noMatches : m.emptyLibrary"
      :description="status.assets.length ? m.tryAnotherSearch : undefined" />
    <LibraryTracks v-else-if="view === 'tracks'" :assets="filtered" :sort="sort" :focus="focus" @edit="edit" />
    <div v-else-if="view === 'albums'" class="album-list">
      <LazyDetails v-for="album in shownAlbums" :key="album.name" class="album" :open="albums.length === 1">
        <template #summary>
          <ChevronRight class="folder-chevron" :size="16" aria-hidden="true" />
          <CoverArt :url="album.cover" kind="album" />
          <strong class="wrap-anywhere">{{ album.name }}</strong><span>{{ m.trackCount(album.assets.length) }}</span>
        </template>
        <ul><LibraryItem v-for="asset in album.assets" :key="asset.id" :asset="asset" :queue="album.assets" @edit="edit" /></ul>
      </LazyDetails>
    </div>
    <div v-else-if="tree" class="folder-tree"><FolderItems :folder="tree" @edit="edit" /></div>
  </template>

  <MetadataDialog v-model:open="editOpen" :asset="editing" @saved="report(m.metadataSaved); refresh()"
    @cover-saved="report(m.coverSaved); refresh()" />
</template>
