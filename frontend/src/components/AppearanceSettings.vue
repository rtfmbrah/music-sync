<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Field, FieldLabel } from "@/components/ui/field"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { accents, appearance, themes, type Accent, type Theme } from "@/lib/appearance"

const themeLabel: Record<Theme, string> = { system: m.themeSystem, dark: m.themeDark, light: m.themeLight }
const accentLabel: Record<Accent, string> = { amber: m.accentAmber, sky: m.accentSky, teal: m.accentTeal, pink: m.accentPink }
</script>

<template>
  <div class="form-stack">
    <Field class="w-auto">
      <FieldLabel id="theme-label">{{ m.theme }}</FieldLabel>
      <ToggleGroup :model-value="appearance.theme" type="single" variant="outline" aria-labelledby="theme-label"
        @update:model-value="value => { if (themes.includes(value as Theme)) appearance.theme = value as Theme }">
        <ToggleGroupItem v-for="theme in themes" :key="theme" :value="theme">{{ themeLabel[theme] }}</ToggleGroupItem>
      </ToggleGroup>
    </Field>
    <fieldset>
      <legend class="mb-3 text-sm font-medium">{{ m.accentColour }}</legend>
      <div class="swatches">
        <label v-for="accent in accents" :key="accent" class="swatch" :data-accent="accent">
          <input v-model="appearance.accent" type="radio" name="accent" :value="accent" />
          <span class="swatch-dot" aria-hidden="true" />
          {{ accentLabel[accent] }}
        </label>
      </div>
    </fieldset>
  </div>
</template>
