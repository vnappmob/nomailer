<script setup lang="ts">
/** An icon: the app's own, or one of the few that only this window has. */
import { computed } from "vue";
import Icon from "../src/lib/Icon.svelte";
import SveltePart from "./SveltePart.vue";

const OWN: Partial<Record<string, string[]>> = {
  minus: ["M3.5 8h9"],
  broken: ["M4 1.75h5.25L12 4.5v9.75H4Z", "M9.25 1.75V4.5H12M6.4 7.6l3.2 3.2M9.6 7.6l-3.2 3.2"],
  big: ["M4 1.75h5.25L12 4.5v9.75H4Z", "M9.25 1.75V4.5H12M8 11.5v-4M6.3 9 8 7.3 9.7 9"],
};
const props = withDefaults(defineProps<{ name: string; size?: number }>(), { size: 16 });
const paths = computed(() => OWN[props.name]);
</script>

<template>
  <svg v-if="paths" class="glyph" viewBox="0 0 16 16" :width="size" :height="size" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path v-for="d in paths" :key="d" :d="d" />
  </svg>
  <SveltePart v-else :key="name" class="glyph" :part="Icon" :with="{ name, size }" />
</template>
