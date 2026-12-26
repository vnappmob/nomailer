<script setup lang="ts">
/** A Svelte component of the app inside this window, so that there is one of each. Its props are read once: give it a `key` that changes with them. */
import { mount, unmount, type Component } from "svelte";
import { onBeforeUnmount, onMounted, useTemplateRef } from "vue";

const props = defineProps<{ part: unknown; with: Record<string, unknown> }>();
const at = useTemplateRef<HTMLElement>("at");
let made: Record<string, unknown> | null = null;
onMounted(() => (made = mount(props.part as Component<Record<string, unknown>>, { target: at.value!, props: props.with })));
onBeforeUnmount(() => made && void unmount(made));
</script>

<template>
  <span ref="at" class="svelte-part"></span>
</template>
