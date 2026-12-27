<script setup lang="ts">
/** The foot of the window: the sheets or the page number, the sums, and the zoom. */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from "vue";
import Glyph from "./Glyph.vue";
import { MAC } from "./parts";
import { clampZoom, nextZoom, type View } from "./view";

const props = defineProps<{ view: View; narrow: boolean }>();
const emit = defineEmits<{ zoom: [percent: number]; reset: []; sheet: [index: number] }>();
const mod = MAC ? "⌘" : "Ctrl+";
const stats = computed(() => (props.narrow ? props.view.stats.filter((s) => s.label === "Sum") : props.view.stats));

// ---- the sheets ----
const tabs = useTemplateRef<HTMLElement>("tabs");
const scrolls = ref(false);
const measure = () => (scrolls.value = !!tabs.value && tabs.value.scrollWidth > tabs.value.clientWidth + 1);
let observer: ResizeObserver | null = null;
onMounted(() => {
  if (!tabs.value) return;
  observer = new ResizeObserver(() => requestAnimationFrame(measure));
  observer.observe(tabs.value);
});
onBeforeUnmount(() => observer?.disconnect());
const tab = (index: number) => tabs.value?.querySelectorAll<HTMLElement>("[role='tab']")[index];
watch([() => props.view.sheet, () => props.view.sheets.length], async () => {
  await nextTick();
  measure();
  tab(props.view.sheet)?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
});
const scrollTabs = (dir: 1 | -1) => tabs.value?.scrollBy({ left: dir * Math.max(80, tabs.value.clientWidth * 0.7) });

async function onKey(e: KeyboardEvent) {
  const last = props.view.sheets.length - 1;
  const to = { ArrowLeft: Math.max(0, props.view.sheet - 1), ArrowRight: Math.min(last, props.view.sheet + 1), Home: 0, End: last }[e.key];
  if (to === undefined || e.metaKey || e.ctrlKey || e.altKey) return;
  e.preventDefault();
  emit("sheet", to);
  await nextTick();
  tab(to)?.focus();
}
</script>

<template>
  <footer class="foot" :class="{ workbook: view.sheets.length }">
    <template v-if="view.sheets.length">
      <span v-if="scrolls" class="tab-arrows">
        <button type="button" class="quiet nm icon" tabindex="-1" title="Scroll the sheets back" aria-label="Scroll the sheets back" @click="scrollTabs(-1)"><Glyph name="chevronLeft" :size="12" /></button>
        <button type="button" class="quiet nm icon" tabindex="-1" title="Scroll the sheets forward" aria-label="Scroll the sheets forward" @click="scrollTabs(1)"><Glyph name="chevronRight" :size="12" /></button>
      </span>
      <div ref="tabs" class="tabs" role="tablist" aria-label="Sheets" @keydown="onKey">
        <button v-for="(name, i) in view.sheets" :key="name" type="button" class="nm" role="tab" :aria-selected="i === view.sheet" aria-controls="office-content" :tabindex="i === view.sheet ? 0 : -1" @click="emit('sheet', i)">{{ name }}</button>
      </div>
    </template>
    <span v-else class="place" role="status" :title="narrow ? view.note : undefined">{{ view.place }}</span>
    <span class="end">
      <span v-if="view.note && !narrow" class="note">{{ view.note }}</span>
      <span v-if="stats.length" class="stats" role="status"><span v-for="s in stats" :key="s.label">{{ s.label }}: {{ s.text }}</span></span>
      <span class="zoom" role="group" aria-label="Zoom">
        <button type="button" class="quiet nm icon" :title="`Zoom out (${mod}−)`" aria-label="Zoom out" :disabled="view.percent <= 10" @click="emit('zoom', nextZoom(view.percent, -1))"><Glyph name="minus" :size="13" /></button>
        <button type="button" class="quiet nm percent" :title="`Back to the starting size (${mod}0)`" :aria-label="`Zoom ${clampZoom(view.percent)}%, back to the starting size`" @click="emit('reset')">{{ view.percent }}%</button>
        <button type="button" class="quiet nm icon" :title="`Zoom in (${mod}+)`" aria-label="Zoom in" :disabled="view.percent >= view.most" @click="emit('zoom', nextZoom(view.percent, 1, view.most))"><Glyph name="plus" :size="13" /></button>
      </span>
    </span>
  </footer>
</template>
