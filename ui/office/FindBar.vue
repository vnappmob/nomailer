<script setup lang="ts">
/** The one Find of the window, for all three kinds of file. */
import { computed, onMounted, ref, useTemplateRef } from "vue";
import Glyph from "./Glyph.vue";
import { countText, type FindState } from "./view";
import { MAC } from "./parts";

const props = defineProps<{ find: FindState }>();
const emit = defineEmits<{ search: [query: string]; next: [dir: 1 | -1]; close: [] }>();
const input = useTemplateRef<HTMLInputElement>("input");
const text = ref(props.find.query);
const count = computed(() => countText(props.find));
const shift = MAC ? "⇧↩" : "Shift+Enter";
const enter = MAC ? "↩" : "Enter";

function focus() {
  input.value?.focus();
  input.value?.select();
}
onMounted(focus);
defineExpose({ focus });

function onKey(e: KeyboardEvent) {
  if (e.isComposing) return;
  if (e.key === "Enter") emit("next", e.shiftKey ? -1 : 1);
  else if (e.key === "Escape") emit("close");
  else return;
  e.preventDefault();
  e.stopPropagation();
}
</script>

<template>
  <div class="findbar" role="search" @keydown="onKey">
    <span class="field">
      <Glyph name="search" :size="13" />
      <input ref="input" v-model="text" type="text" aria-label="Find in this file" placeholder="Find in this file" spellcheck="false" autocomplete="off" @input="emit('search', text)" />
      <span class="count" role="status">{{ count }}</span>
    </span>
    <button type="button" class="quiet nm icon" :title="`Previous match (${shift})`" aria-label="Previous match" :disabled="!find.hits" @click="emit('next', -1)" @keydown.enter.stop><Glyph name="chevronUp" /></button>
    <button type="button" class="quiet nm icon" :title="`Next match (${enter})`" aria-label="Next match" :disabled="!find.hits" @click="emit('next', 1)" @keydown.enter.stop><Glyph name="chevronDown" /></button>
    <button type="button" class="quiet nm icon end" title="Close find (Esc)" aria-label="Close find" @click="emit('close')" @keydown.enter.stop><Glyph name="close" /></button>
  </div>
</template>
