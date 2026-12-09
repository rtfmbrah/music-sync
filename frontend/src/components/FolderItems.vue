<script setup lang="ts">
import { ChevronRight, FolderOpen } from "@lucide/vue"
import LibraryItem from "@/components/LibraryItem.vue"
import type { Asset } from "@/lib/api"
import type { Folder } from "@/lib/library"

defineProps<{ folder: Folder }>()
defineEmits<{ edit: [asset: Asset] }>()
</script>

<template>
  <ul class="folder-items">
    <li v-for="child in folder.folders" :key="child.name">
      <details class="folder-node">
        <summary><ChevronRight class="folder-chevron" :size="16" aria-hidden="true" /><FolderOpen class="text-muted-foreground" :size="16" aria-hidden="true" /><span>{{ child.name }}</span></summary>
        <FolderItems :folder="child" @edit="$emit('edit', $event)" />
      </details>
    </li>
    <LibraryItem v-for="asset in folder.assets" :key="asset.id" :asset="asset" :queue="folder.assets" show-filename @edit="$emit('edit', $event)" />
  </ul>
</template>
