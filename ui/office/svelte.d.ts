declare module "*.svelte" {
  import type { Component } from "svelte";
  const part: Component<Record<string, unknown>>;
  export default part;
}
