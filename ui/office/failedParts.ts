/** The pages or slides that could not be drawn: each says so where it stands, and the rest stays readable. */
import { computed, ref } from "vue";
import { partText } from "./host";

export function failedParts(selector: (part: number) => string) {
  const failed = ref(new Set<number>());
  const css = computed(() =>
    [...failed.value].map((n) => `${selector(n)}::after { content: ${JSON.stringify(partText())}; position: absolute; inset: 0; display: grid; place-items: center; color: #4b5563; }`).join("\n"),
  );
  async function watch<T>(part: number, ask: () => Promise<T>): Promise<T> {
    const set = (bad: boolean) => {
      if (failed.value.has(part) === bad) return;
      const next = new Set(failed.value);
      if (bad) next.add(part);
      else next.delete(part);
      failed.value = next;
    };
    try {
      const answer = await ask();
      set(false);
      return answer;
    } catch (e) {
      // A conflict is asked again with the version of now.
      if ((e as { kind?: string }).kind !== "conflict") set(true);
      throw e;
    }
  }
  return { css, watch };
}
