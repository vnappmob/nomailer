<script lang="ts" module>
  /**
   * Outline icons on a 16 by 16 grid, drawn with a 1.5 px stroke; the set of
   * the agreed mockups (D28). Each entry is the inner markup of the SVG: fixed
   * strings in this file, never data from mail or the network.
   */
  const ICONS = {
    print: "<path d='M4.5 5.5V2h7v3.5M4.5 11.5h-2a1 1 0 0 1-1-1V6.5a1 1 0 0 1 1-1h11a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-2'/><rect x='4.5' y='9' width='7' height='5'/>",
    mail: "<rect x='1.75' y='3.25' width='12.5' height='9.5' rx='1.75'/><path d='M2.5 4.5 8 8.75l5.5-4.25'/>",
    calendar: "<rect x='1.75' y='2.75' width='12.5' height='11.5' rx='1.75'/><path d='M1.75 6.25h12.5M5.25 1.25v3M10.75 1.25v3'/>",
    contacts: "<circle cx='6' cy='5.5' r='2.5'/><path d='M1.5 13.5c.6-2.3 2.3-3.5 4.5-3.5s3.9 1.2 4.5 3.5M10.5 3.2a2.3 2.3 0 0 1 0 4.6M12.2 10.3c1.1.5 1.9 1.6 2.3 3.2'/>",
    settings: "<circle cx='8' cy='8' r='2'/><path d='M6.9 1.8h2.2l.4 1.7 1.3.7 1.6-.6 1.1 1.9-1.3 1.2v1.5l1.3 1.2-1.1 1.9-1.6-.6-1.3.7-.4 1.7H6.9l-.4-1.7-1.3-.7-1.6.6-1.1-1.9 1.3-1.2V6.7L2.5 5.5l1.1-1.9 1.6.6 1.3-.7z'/>",
    compose: "<path d='M10.6 2.4a1.4 1.4 0 0 1 2 2L6 11l-2.8.8L4 9z'/><path d='M2 14.25h12'/>",
    trash: "<path d='M2.5 4.25h11M6 4.25V2.75h4v1.5M4 4.25l.7 9.5h6.6l.7-9.5M6.75 7v4M9.25 7v4'/>",
    archive: "<rect x='1.75' y='2.5' width='12.5' height='3.5' rx='1'/><path d='M2.75 6v6.25a1 1 0 0 0 1 1h8.5a1 1 0 0 0 1-1V6M6.5 8.75h3'/>",
    move: "<path d='M1.75 4.5a1 1 0 0 1 1-1h3l1.5 1.5h6a1 1 0 0 1 1 1v6.25a1 1 0 0 1-1 1H2.75a1 1 0 0 1-1-1z'/><path d='M6 9.25h4.25M8.6 7.6l1.65 1.65L8.6 10.9'/>",
    reply: "<path d='M6 3.5 2 7.5l4 4'/><path d='M2.5 7.5H9a4.5 4.5 0 0 1 4.5 4.5v.5'/>",
    replyAll: "<path d='M5 3.5 1 7.5l4 4M8.5 3.5l-4 4 4 4'/><path d='M5 7.5h5a4.5 4.5 0 0 1 4.5 4.5v.5'/>",
    forward: "<path d='m10 3.5 4 4-4 4'/><path d='M13.5 7.5H7A4.5 4.5 0 0 0 2.5 12v.5'/>",
    inboxes: "<path d='M2 10h3.5l1 2h3l1-2H14M2 10l1.75-5h8.5L14 10v3.5H2zM4.5 2.75h7'/>",
    flag: "<path d='M3.5 14.5V2.25M3.5 2.75h8.25L10 5.75l1.75 3H3.5'/>",
    unread: "<rect x='1.5' y='4' width='11' height='8.75' rx='1.5'/><path d='M2.25 5 7 8.75 11.75 5'/><circle cx='13.25' cy='3.5' r='1.75' fill='currentColor' stroke='none'/>",
    rules: "<path d='M2 3h12l-4.5 5.5V13l-3 1.5v-6z'/>",
    search: "<circle cx='7' cy='7' r='4.5'/><path d='m10.5 10.5 3.5 3.5'/>",
    sync: "<path d='M13.5 6.5A5.5 5.5 0 0 0 3.2 4.8M2.5 9.5a5.5 5.5 0 0 0 10.3 1.7'/><path d='M3 2v3h3M13 14v-3h-3'/>",
    importanceHigh: "<path d='M8 2.5v7M8 12.6v.01' stroke-width='2'/>",
    importanceLow: "<path d='M8 2.5v9M4.5 8.5 8 12l3.5-3.5'/>",
    attach: "<path d='m13 7.5-5 5a3.2 3.2 0 0 1-4.5-4.5L9 2.5a2.1 2.1 0 0 1 3 3L6.6 11a1 1 0 0 1-1.5-1.5L10 4.6'/>",
    computer: "<rect x='1.75' y='2.75' width='12.5' height='8.5' rx='1.25'/><path d='M5.5 14h5M8 11.25V14'/>",
    edit: "<path d='M10.5 2.5l3 3-8 8H2.5v-3Z'/>",
    lock: "<rect x='3.25' y='7' width='9.5' height='7' rx='1.5'/><path d='M5.25 7V5a2.75 2.75 0 0 1 5.5 0v2'/>",
    popout: "<path d='M9 2.5h4.5V7M13.5 2.5 7.5 8.5'/><path d='M12 9.5v3a1 1 0 0 1-1 1H3.5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h3'/>",
    chevronDown: "<path d='m4 6 4 4 4-4'/>",
    chevronLeft: "<path d='M10 3.5 5.5 8l4.5 4.5'/>",
    sidebar: "<rect x='1.75' y='2.75' width='12.5' height='10.5' rx='1.75'/><path d='M6 2.75v10.5'/>",
    paneRight: "<rect x='1.75' y='2.75' width='12.5' height='10.5' rx='1.75'/><path d='M9 2.75v10.5'/>",
    paneBottom: "<rect x='1.75' y='2.75' width='12.5' height='10.5' rx='1.75'/><path d='M1.75 8h12.5'/>",
    paneOff: "<rect x='1.75' y='2.75' width='12.5' height='10.5' rx='1.75'/>",
    offline: "<path d='M2 2l12 12M4.2 6.4a6 6 0 0 1 2.3-1.2M10.5 5.6A6 6 0 0 1 12 6.4M6 9.2a3.5 3.5 0 0 1 2.2-.8M8 12.2h.01'/>",
    chevronRight: "<path d='m6 3.5 4.5 4.5L6 12.5'/>",
    imageOff: "<rect x='2' y='2.5' width='12' height='11' rx='1.5'/><path d='m2.5 11 3.5-3.5 3 3 1.5-1.5 3 3M1.5 1.5l13 13'/>",
    plus: "<path d='M8 3v10M3 8h10'/>",
    calendarAdd: "<rect x='2.25' y='3.25' width='11.5' height='10.5' rx='1.5'/><path d='M2.25 6.25h11.5M5.5 1.75v3M10.5 1.75v3M8 8.25v3.5M6.25 10h3.5'/>",
    /** My Day (card ux-119; the `today` icon of the approved screen #md-pane). */
    today: "<rect x='1.75' y='2.75' width='12.5' height='11.5' rx='1.75'/><path d='M1.75 6.25h12.5'/><circle cx='8' cy='10' r='1.6' fill='currentColor' stroke='none'/>",
    calendarAllDay: "<rect x='2.25' y='3.25' width='11.5' height='10.5' rx='1.5'/><path d='M2.25 6.25h11.5M5.5 1.75v3M10.5 1.75v3'/><rect x='4.5' y='8.5' width='7' height='2.5' rx='.75'/>",
    meeting: "<circle cx='6' cy='6' r='2.25'/><path d='M2 13.25c.5-2.2 2-3.25 4-3.25s3.5 1.05 4 3.25'/><circle cx='11.5' cy='5.5' r='1.75'/><path d='M11 9.6c1.6 0 2.7.9 3.1 2.6'/>",
    bell: "<path d='M4 11V7a4 4 0 0 1 8 0v4l1.5 1.5h-11z'/><path d='M6.5 14a1.5 1.5 0 0 0 3 0'/>",
    bellOff: "<path d='M4 11V7a4 4 0 0 1 6.2-3.3M12 7v4l1.5 1.5h-11z'/><path d='M6.5 14a1.5 1.5 0 0 0 3 0'/><path d='m2.5 2.5 11 11'/>",
    keyboard: "<rect x='1.5' y='4' width='13' height='8' rx='1.5'/><path d='M4 6.75h1M7 6.75h1M10 6.75h2M4.5 9.5h7'/>",
    shield: "<path d='M8 1.5 13.5 3.5v4c0 3.3-2.3 5.9-5.5 7-3.2-1.1-5.5-3.7-5.5-7v-4z'/>",
    globe: "<circle cx='8' cy='8' r='6.25'/><path d='M1.75 8h12.5M8 1.75c1.75 1.7 2.6 3.8 2.6 6.25S9.75 12.55 8 14.25M8 1.75C6.25 3.45 5.4 5.55 5.4 8s.85 4.55 2.6 6.25'/>",
    external: "<path d='M9 2.5h4.5V7M13.5 2.5 7.5 8.5'/><path d='M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3'/>",
    import: "<path d='M8 2v8M5 7l3 3 3-3'/><path d='M2.5 10.5v2a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-2'/>",
    info: "<circle cx='8' cy='8' r='6.25'/><path d='M8 7.25v4M8 4.85v.05'/>",
    check: "<path d='m3 8.5 3 3 7-7'/>",
    template: "<path d='M3.5 1.75h6l3 3v9.5h-9z'/><path d='M9.5 1.75v3h3M5.5 8h5M5.5 10.5h5'/>",
    quickText: "<path d='M9 1.75 4 9h3.5L7 14.25 12 7H8.5z'/>",
    tag: "<path d='M1.75 2.75v4.6l6.9 6.9 5.6-5.6-6.9-6.9H2.75a1 1 0 0 0-1 1z'/><circle cx='5' cy='5.5' r='1.1'/>",
    minimise: "<path d='M3.5 12h9'/>",
    maximise: "<rect x='3' y='3' width='10' height='10' rx='1.5'/>",
    restore: "<path d='M5.5 5.5V3.75a1 1 0 0 1 1-1h5.75a1 1 0 0 1 1 1V9.5a1 1 0 0 1-1 1H10.5'/><rect x='2.75' y='5.5' width='7.75' height='7.75' rx='1'/>",
    close: "<path d='m4 4 8 8M12 4l-8 8'/>",
    clock: "<circle cx='8' cy='8' r='6.25'/><path d='M8 4.5V8l2.5 1.5'/>",
    pin: "<path d='M6 1.75h4M6.75 1.75v4L4.5 8.5h7L9.25 5.75v-4M8 8.5v5.75'/>",
    more: "<path d='M3.5 8h.01M8 8h.01M12.5 8h.01' stroke-width='2.4'/>",
    user: "<circle cx='8' cy='5.5' r='3'/><path d='M2.5 14c.7-2.6 2.8-4 5.5-4s4.8 1.4 5.5 4'/>",
    sliders: "<path d='M2 4.5h7M12 4.5h2M2 11.5h2M7 11.5h7'/><circle cx='10.5' cy='4.5' r='1.5'/><circle cx='5.5' cy='11.5' r='1.5'/>",
    palette: "<path d='M8 1.75a6.25 6.25 0 1 0 0 12.5c.9 0 1.25-.6 1.25-1.2 0-.8-.6-1.1-.6-1.8 0-.7.55-1.25 1.25-1.25h1.6a2.75 2.75 0 0 0 2.75-2.75c0-3.1-2.8-5.5-6.25-5.5z'/><circle cx='5' cy='7' r='.8'/><circle cx='7.5' cy='4.75' r='.8'/><circle cx='10.5' cy='5.5' r='.8'/>",
    pulse: "<path d='M1.5 8h3l1.5-4 3 8 1.5-4h4'/>",
    signature: "<path d='M2 12.5c2-3 3-8 4.5-8S6 11 8 11s2-3 3-3 1 2.5 3 2.5M2 14.5h12'/>",
    read: "<path d='M2 7l6-4 6 4v6H2zM2 7l6 4 6-4'/>",
    star: "<path d='m8 1.9 1.85 3.9 4.15.55-3.05 2.9.75 4.15L8 11.3l-3.7 2.1.75-4.15L2 6.35l4.15-.55z'/>",
    sortv: "<path d='M5 2.75v10.5M2.5 10.75 5 13.25l2.5-2.5M11 13.25V2.75M8.5 5.25 11 2.75l2.5 2.5'/>",
    filter: "<path d='M2 3.5h12l-4.5 5.25v4l-3 1.5v-5.5z'/>",
    send: "<path d='M14.25 1.75 6.9 9.1M14.25 1.75 9.9 14.25 6.9 9.1 1.75 6.1z'/>",
    bulletList: "<path d='M6 4h8M6 8h8M6 12h8'/><path d='M2.5 4h.01M2.5 8h.01M2.5 12h.01' stroke-width='2.2'/>",
    numberedList: "<path d='M6.5 4h7.5M6.5 8h7.5M6.5 12h7.5M2 2.75l1-.5v3.25M1.75 9.25c.2-.6 1.75-.75 1.75.25 0 .7-1.75 1.5-1.75 2.25h1.9'/>",
    warning: "<path d='M8 2.25 14.25 13.25H1.75Z'/><path d='M8 6.5v3M8 11.4v.1'/>",
    link: "<path d='M6.75 9.25a2.75 2.75 0 0 0 3.9 0l2.1-2.1a2.75 2.75 0 0 0-3.9-3.9l-.9.9'/><path d='M9.25 6.75a2.75 2.75 0 0 0-3.9 0l-2.1 2.1a2.75 2.75 0 0 0 3.9 3.9l.9-.9'/>",
    image: "<rect x='1.75' y='2.75' width='12.5' height='10.5' rx='1.5'/><circle cx='5.5' cy='6.25' r='1.25'/><path d='m2.5 12 3.75-3.75 2.5 2.5 1.75-1.75 3 3'/>",
    alignLeft: "<path d='M2 3.5h12M2 6.5h8M2 9.5h12M2 12.5h8'/>",
    alignCenter: "<path d='M2 3.5h12M4 6.5h8M2 9.5h12M4 12.5h8'/>",
    alignRight: "<path d='M2 3.5h12M6 6.5h8M2 9.5h12M6 12.5h8'/>",
    alignJustify: "<path d='M2 3.5h12M2 6.5h12M2 9.5h12M2 12.5h12'/>",
    indent: "<path d='M2 3h12M7 6.5h7M7 10h7M2 13.5h12M2 6l2.5 2.25L2 10.5'/>",
    outdent: "<path d='M2 3h12M7 6.5h7M7 10h7M2 13.5h12M4.5 6 2 8.25l2.5 2.25'/>",
    table: "<rect x='1.75' y='2.75' width='12.5' height='10.5' rx='1.25'/><path d='M1.75 6.25h12.5M1.75 9.75h12.5M6 2.75v10.5M10 2.75v10.5'/>",
    rowAbove: "<rect x='2' y='7' width='12' height='6' rx='1'/><path d='M8 1.5v4M6 3.5h4'/>",
    rowBelow: "<rect x='2' y='3' width='12' height='6' rx='1'/><path d='M8 10.5v4M6 12.5h4'/>",
    columnLeft: "<rect x='7' y='2' width='6' height='12' rx='1'/><path d='M1.5 8h4M3.5 6v4'/>",
    columnRight: "<rect x='3' y='2' width='6' height='12' rx='1'/><path d='M10.5 8h4M12.5 6v4'/>",
    mergeCells: "<rect x='2' y='3.5' width='12' height='9' rx='1'/><path d='M5 8h6M9.5 6.5 11 8l-1.5 1.5M6.5 6.5 5 8l1.5 1.5'/>",
    splitCell: "<rect x='2' y='3.5' width='12' height='9' rx='1'/><path d='M8 3.5v9'/>",
    shading: "<path d='M3 9.5 8 4.5l4 4-5 5Z'/><path d='M12.5 11.5c0 1 .5 2 1 2s1-1 1-2-1-2-1-2-1 1-1 2Z'/>",
    borders: "<rect x='2.5' y='2.5' width='11' height='11' rx='1' stroke-dasharray='1.5 1.5'/><path d='M2.5 8h11M8 2.5v11'/>",
    tableProps: "<path d='M3 4h10M3 8h10M3 12h10'/><circle cx='6' cy='4' r='1.3'/><circle cx='10' cy='8' r='1.3'/><circle cx='5' cy='12' r='1.3'/>",
    find: "<circle cx='7' cy='7' r='4.5'/><path d='m10.5 10.5 3 3'/>",
    replace: "<path d='M2.5 5.5h8l-2-2M13.5 10.5h-8l2 2'/>",
    wordCount: "<path d='M2.5 4h11M2.5 8h11M2.5 12h6'/><path d='M11 11h3M12.5 9.5v3'/>",
    plainText: "<path d='M3 3.5h10M8 3.5v9M5.5 12.5h5'/>",
    mention: "<circle cx='8' cy='8' r='2.5'/><path d='M10.5 8v1a2 2 0 0 0 4 0V8a6.5 6.5 0 1 0-2.6 5.2'/>",
    chevronUp: "<path d='M4 10l4-4 4 4'/>",
    expandAll: "<path d='M5 3.5l3 3 3-3M5 9l3 3 3-3'/>",
    collapseAll: "<path d='M5 6.5l3-3 3 3M5 12.5l3-3 3 3'/>",
    highlight: "<path d='m9.5 2.5 4 4-5.5 5.5H4v-4z'/><path d='M2 14.5h12'/>",
    undo: "<path d='M5.5 3.5 2.5 6.5l3 3'/><path d='M2.5 6.5h7a3.5 3.5 0 0 1 0 7H7'/>",
    redo: "<path d='M10.5 3.5l3 3-3 3'/><path d='M13.5 6.5h-7a3.5 3.5 0 0 0 0 7H9'/>",
    strike: "<path d='M11 4.5C10.4 3.3 9.3 2.75 8 2.75c-1.8 0-3 1-3 2.4 0 .9.5 1.5 1.3 1.9M2.5 8h11M10.4 9.6c.4.4.6.9.6 1.5 0 1.4-1.3 2.4-3.1 2.4-1.5 0-2.7-.6-3.3-1.8'/>",
    clearFormat: "<path d='M3.5 3h8M7.5 3 5.5 12'/><path d='M9.5 9.5l4 4M13.5 9.5l-4 4'/>",
    painter: "<rect x='2.5' y='2' width='9' height='4' rx='1'/><path d='M11.5 4h2v3.5H8v2'/><rect x='7' y='9.5' width='2' height='4.5' rx='.6'/>",
    horizontalLine: "<path d='M2 8h12'/><path d='M4 4.5h8M4 11.5h8' stroke-dasharray='1.2 2'/>",
    emoji: "<circle cx='8' cy='8' r='6'/><path d='M5.5 9.5a3 3 0 0 0 5 0'/><path d='M6 6.4h.01M10 6.4h.01' stroke-width='2'/>",
    paste: "<rect x='3' y='3' width='10' height='11' rx='1.5'/><path d='M6 1.75h4v2.5H6z'/>",
    altText: "<rect x='2' y='3' width='12' height='10' rx='1.5'/><path d='M4.6 10.5l1.6-5 1.6 5M5.2 9h2.2M9.8 5.5v5h2'/>",
    resize: "<path d='M9.5 2.5h4v4M13.5 2.5 9 7M6.5 13.5h-4v-4M2.5 13.5 7 9'/>",
    copy: "<rect x='5.25' y='5.25' width='8.5' height='8.5' rx='1.5'/><path d='M10.75 5.25V3.5a1.25 1.25 0 0 0-1.25-1.25h-6A1.25 1.25 0 0 0 2.25 3.5v6a1.25 1.25 0 0 0 1.25 1.25h1.75'/>",
    ban: "<circle cx='8' cy='8' r='5.75'/><path d='M3.9 3.9l8.2 8.2'/>",
    eye: "<path d='M1.5 8S3.75 3.5 8 3.5 14.5 8 14.5 8 12.25 12.5 8 12.5 1.5 8 1.5 8z'/><circle cx='8' cy='8' r='2'/>",
  } as const;

  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  let { name, size = 16 }: { name: IconName; size?: number } = $props();
</script>

<svg class="icon" viewBox="0 0 16 16" width={size} height={size} aria-hidden="true">
  {@html ICONS[name]}
</svg>

<style>
  .icon {
    flex-shrink: 0;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
