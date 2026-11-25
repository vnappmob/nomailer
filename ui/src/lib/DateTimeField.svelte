<script lang="ts">
  import DateField from "./DateField.svelte";
  import TimeField from "./TimeField.svelte";

  /**
   * A date field and a time field side by side, for a `YYYY-MM-DDTHH:MM`
   * value, the format of the native `datetime-local` input (ux-08). An empty
   * value stays empty until both parts are set; a date alone takes 09:00.
   */
  let {
    value = $bindable(""),
    label,
    disabled = false,
  }: {
    value?: string;
    /** Names both parts: "<label> date" and "<label> time". */
    label: string;
    disabled?: boolean;
  } = $props();

  const parts = $derived({ date: value.slice(0, 10), time: value.slice(11, 16) });

  function update(date: string, time: string) {
    value = date ? `${date}T${time || "09:00"}` : "";
  }
</script>

<span class="date-time">
  <DateField
    value={parts.date}
    label="{label} date"
    {disabled}
    onchange={(d) => update(d, parts.time)}
  />
  <TimeField
    value={parts.time}
    label="{label} time"
    disabled={disabled || !parts.date}
    onchange={(t) => update(parts.date, t)}
  />
</span>

<style>
  .date-time {
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
