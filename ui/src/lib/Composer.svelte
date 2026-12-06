<script lang="ts">
  import { safeImageSrc } from "./safeImage";
  import { onDestroy, onMount, tick } from "svelte";
  import { Editor, type JSONContent } from "@tiptap/core";
  import type { Address, CoreBridge, Draft, DraftAttachment, DraftFields, Importance, PictureDropEvent, AttachmentDropEvent, Template } from "../bridge";
  import { fileSize } from "./format";
  import {
    failPending,
    finishPending,
    imageFiles,
    imageName,
    isSupportedImage,
    replyHeading,
    startPending,
    type Pending,
  } from "./composerWindow";
  import ColourPicker from "./ColourPicker.svelte";
  import Icon from "./Icon.svelte";
  import RecipientField from "./RecipientField.svelte";
  import AddressPicker from "./AddressPicker.svelte";
  import {
    addRecipients,
    BOXES,
    externalRecipients,
    domainOf,
    formatRecipients,
    nameList,
    parseRecipients,
    type Boxes,
    type Recipient,
  } from "./recipients";
  import { applyChoice, checkNames, hasUnresolved, type NameQuestion } from "./checkNames";
  import CheckNamesDialog from "./CheckNamesDialog.svelte";
  import type { PickerBox } from "./addressPicker";
  import { commentLabel, commentStart, marksComments, type CommentPrefs } from "./commentMark";
  import { editorVars, fontFor, isDefaultFont, SYSTEM_FONT_STACK, withDefaultFont } from "./composeDefaults";
  import {
    bodyPictureProblem,
    DEFAULT_SIZE_PT,
    FONT_FAMILIES,
    fontLabel,
    HIGHLIGHT_COLOURS,
    matchingPreset,
    PICTURE_PRESETS,
    presetSize,
    sizeOptions,
    sizeStyle,
    sizeValue,
    type Alignment,
    type PicturePreset,
  } from "./composerFormat";
  import { bindingLabel, IS_MAC, shortcutFor } from "./shortcuts";
  import { NodeSelection, TextSelection } from "@tiptap/pm/state";
  import { closeHistory } from "@tiptap/pm/history";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import LinkDialog from "./LinkDialog.svelte";
  import AltTextDialog from "./AltTextDialog.svelte";
  import { naturalSize, ResizablePicture } from "./pictureView";
  import { clearFormatting, ComposerKeys, copyFormat, pasteFormat, type CopiedFormat } from "./composerKeys";
  import { cleanPastedHtml, textParagraphs } from "./pasteClean";
  import { foldedGroups, moreSections, TOOLBAR, type MoreItem } from "./toolbarFit";
  import { rovingToolbar } from "./roving";
  import {
    applyTextStyle,
    editorExtensions,
    findRun,
    isBlank,
    signatureNodes,
    type SignaturePlacement,
  } from "./signature";
  import { dataUrl, signatureFor, TEXT_COLOURS } from "./signatureContent";
  import {
    accountOf,
    allIdentities,
    allOnBehalf,
    chooseFrom,
    fromKey,
    fromLabel,
    groupLabel,
    initialIdentity,
    onBehalfNote,
    showGroups,
    type FromGroup,
  } from "./fromAccounts";

  import SendLater from "./SendLater.svelte";
  import SaveAsTemplate from "./SaveAsTemplate.svelte";
  import TemplateMenu from "./TemplateMenu.svelte";
  import { bodyForTemplate, findTrigger, mergeAddresses } from "./templates";
  import { undoReleaseTime } from "./sendLater";
  import { loadPrefs } from "./prefs";
  import { shouldWarn } from "./attachReminder";
  import { withZoom } from "./textZoom";
  import AskDialog from "./AskDialog.svelte";
  import { EDIT_ORIGINAL, FRAME_NOTE, freshNodes, startsWithOriginal } from "./quoteBlock";
  import ComposerAttachments from "./ComposerAttachments.svelte";
  import SignatureMenu from "./SignatureMenu.svelte";
  import {
    currentChoice,
    DISCARD,
    needsDiscardConfirm,
    pictureTypeOf,
    runRange,
    signatureMenu,
    type DraftSnapshot,
    type SignatureChoice,
  } from "./composerExtras";

  /** Saves this long after the last change. */
  const AUTOSAVE_MS = 5000;

  let {
    bridge,
    draft,
    from,
    signaturePlacement,
    onclose,
    onpopout,
    onmoved,
    windowed = false,
    idPrefix = "compose",
    onsubject,
    zoom,
    escapeCloses = false,
    oncontact,
  }: {
    /** Text zoom of the quoted original, in percent (card p4-22); read from the preferences when absent. */
    zoom?: number;
    bridge: CoreBridge;
    draft: Draft;
    /** The identities of every account, grouped by account (card ux-10). */
    from: FromGroup[];
    /** The old per-installation setting; decides replies for identities whose reply choice was never saved. */
    signaturePlacement: SignaturePlacement;
    /** `sent` when the message was queued for sending. */
    onclose: (reason: "sent" | "closed" | "discarded") => void;
    /** Inline composers only: saves, then moves the draft to a window of its own. */
    onpopout?: (draftId: number) => void;
    /** The draft moved to another account and has a new id (card ux-10). */
    onmoved?: (draft: Draft) => void;
    /** True in a composer window of its own (card p2-21). */
    windowed?: boolean;
    /** Prefix of the field ids; panels open together need different ones. */
    idPrefix?: string;
    /** Called with the subject as it is typed, for a window title. */
    onsubject?: (subject: string) => void;
    /**
     * Escape closes the composer, keeping the draft (card ux-24): the inline
     * composer and the composer window. A floating panel minimises instead.
     */
    escapeCloses?: boolean;
    /** Add to contacts or Open contact from a recipient's menu (card ux-95); left out in a window that cannot open Contacts. */
    oncontact?: (accountId: number, name: string | null, email: string, contactId: number | null) => void;
  } = $props();

  $effect(() => onsubject?.(subject));

  // Fixed when the composer opens: what the draft replies to or forwards.
  // svelte-ignore state_referenced_locally
  const heading = windowed ? null : replyHeading(draft.subject, draft.isReply ?? draft.quote !== null);
  // svelte-ignore state_referenced_locally
  const isReply = draft.isReply ?? draft.quote !== null;
  /**
   * "Edit original" moved the quote of a complex original into the editor
   * (card ux-91, D89): the frame goes and every save asks the core to drop
   * the quote.
   */
  let quoteMoved = $state(false);
  let askEditOriginal = $state(false);

  // The composer edits its own copy of the draft's fields.
  // svelte-ignore state_referenced_locally
  let identityId = $state<number | null>(initialIdentity(from, draft.accountId, draft.identityId));
  // The draft this composer edits: choosing From on another account moves
  // it, and the store gives it a new id there.
  // svelte-ignore state_referenced_locally
  let draftId = $state(draft.id);
  // svelte-ignore state_referenced_locally
  let accountId = $state(draft.accountId);
  /** The identity before the last change of From, to go back to if a move fails. */
  // svelte-ignore state_referenced_locally
  let committedIdentity: number | null = initialIdentity(from, draft.accountId, draft.identityId);
  // Sending on behalf of a linked account's owner (card p4-16).
  // svelte-ignore state_referenced_locally
  let onBehalfOf = $state<Address | null>(draft.onBehalfOf ?? null);
  let committedBehalf: Address | null = null;
  // svelte-ignore state_referenced_locally
  committedBehalf = onBehalfOf;
  const behalfChoices = $derived(allOnBehalf(from));
  const selectedKey = $derived(fromKey(identityId, onBehalfOf, from));
  let moving = $state(false);
  const identities = $derived(allIdentities(from));
  // svelte-ignore state_referenced_locally
  let to = $state(draft.to);
  // svelte-ignore state_referenced_locally
  let cc = $state(draft.cc);
  // svelte-ignore state_referenced_locally
  let bcc = $state(draft.bcc);
  // svelte-ignore state_referenced_locally
  let subject = $state(draft.subject);
  // svelte-ignore state_referenced_locally
  let showCopies = $state(draft.cc !== "" || draft.bcc !== "");
  /** The receipts the message asks for (card p4-14), in the Options area. */
  // svelte-ignore state_referenced_locally
  let receipts = $state({ read: draft.receipts?.read ?? false, delivery: draft.receipts?.delivery ?? false });
  /** The importance the message is sent with (card ux-21, D67), in the Options area. */
  // svelte-ignore state_referenced_locally
  let importance = $state<Importance>(draft.importance ?? "normal");
  let optionsOpen = $state(false);
  /** The account's server returns delivery receipts. */
  let deliveryOffered = $state(false);
  $effect(() => {
    const a = accountId;
    bridge
      .deliveryReceipts(a)
      .then((v) => (deliveryOffered = v === true))
      .catch(() => (deliveryOffered = false));
  });

  let editorElement: HTMLDivElement | undefined = $state();
  /** The spell-check language and text zoom of the preferences (card p4-22). */
  const composePrefs = (() => {
    try {
      return loadPrefs(() => localStorage);
    } catch {
      return null;
    }
  })();
  const spellLanguage = composePrefs?.spellLanguage ?? "";
  // The default font of this message (card ux-93): read once, when the composer opens.
  const defaultFont = composePrefs ? fontFor(composePrefs, isReply) : null;
  const defaultVars = defaultFont ? editorVars(defaultFont) : "";
  /** The size, in points, of text with no size of its own (card ux-93). */
  const defaultSize = defaultFont?.size ?? DEFAULT_SIZE_PT;
  const comment: CommentPrefs | null = composePrefs
    ? { mark: composePrefs.commentMark, name: composePrefs.commentName, colour: composePrefs.commentColour }
    : null;
  const quoteZoom = $derived(zoom ?? composePrefs?.textZoom ?? 100);
  // Recipients outside the organization (card ux-95, D90): identity domains stand in for the
  // organization's, and only an account with a directory warns.
  let orgDirectory = $state(false);
  let externalDismissed = $state(false);
  $effect(() => {
    const id = accountId;
    orgDirectory = false;
    let live = true;
    bridge
      .directoryList(id)
      .then((d) => {
        if (live) orgDirectory = d.state === "listed";
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  });
  const ownDomains = $derived(
    (from.find((g) => g.accountId === accountId)?.identities ?? []).map((i) => domainOf(i.email)).filter((d): d is string => d !== null),
  );
  const outsiders = $derived(
    orgDirectory && ownDomains.length > 0
      ? externalRecipients([...parseRecipients(to), ...parseRecipients(cc), ...parseRecipients(bcc)], ownDomains)
      : [],
  );
  const isExternal = (email: string) => outsiders.some((r) => r.email.toLowerCase() === email.toLowerCase());

  function removeOutsiders() {
    const gone = new Set(outsiders.map((r) => r.email.toLowerCase()));
    const keep = (field: string) => formatRecipients(parseRecipients(field).filter((r) => !gone.has(r.email.toLowerCase())));
    to = keep(to);
    cc = keep(cc);
    bcc = keep(bcc);
    changed();
  }

  /** Check names (card ux-95, D90): names with several matches wait here for the user's choice. */
  let nameCheck = $state<{ questions: NameQuestion[]; step: number; sending: { sendAt: number | undefined } | null } | null>(null);

  const boxesNow = (): Boxes => ({ to: parseRecipients(to), cc: parseRecipients(cc), bcc: parseRecipients(bcc) });
  function applyBoxes(b: Boxes) {
    to = formatRecipients(b.to);
    cc = formatRecipients(b.cc);
    bcc = formatRecipients(b.bcc);
    changed();
  }

  /**
   * Looks up the names typed without a suggestion. Returns true when none is
   * left to decide; otherwise the dialog is open (`sending` is the Send to
   * continue) or an error says which name nothing matches.
   */
  async function runNameCheck(sending: { sendAt: number | undefined } | null): Promise<boolean> {
    if (!hasUnresolved(boxesNow())) return true;
    const found = await checkNames(bridge, accountId, boxesNow());
    applyBoxes(found.boxes);
    if (found.questions.length > 0) {
      nameCheck = { questions: found.questions, step: 0, sending };
      return false;
    }
    if (found.unresolved.length > 0) {
      error = `No contact matches “${found.unresolved[0]}”. Type an email address, or remove it.`;
      return false;
    }
    return true;
  }

  async function nameChosen(chosen: Parameters<typeof applyChoice>[3]) {
    const check = nameCheck;
    if (!check) return;
    const q = check.questions[check.step];
    if (!q) return;
    applyBoxes(applyChoice(boxesNow(), q.box, q.text, chosen));
    if (check.step + 1 < check.questions.length) {
      nameCheck = { ...check, step: check.step + 1 };
      return;
    }
    nameCheck = null;
    if (check.sending) await send(check.sending.sendAt);
  }

  /** Asking "Did you mean to attach a file?" (card p4-22): the send it holds back. */
  let attachQuestion = $state<{ sendAt: number | undefined } | null>(null);
  let attachQuestionAnchor: HTMLButtonElement | undefined = $state();
  let editor: Editor | null = null;
  /** Bumped on every editor transaction, so toolbar states re-render. */
  let editorVersion = $state(0);

  // ---- templates and quick text (card ux-57, D62) --------------------------------

  /** The account's templates and quick text, read again each time a menu opens. */
  let templateItems = $state<Template[]>([]);
  let templateMenu = $state<Template["kind"] | null>(null);
  let savingAsTemplate = $state(false);
  let saveAsBusy = $state(false);
  let saveAsError = $state<string | null>(null);

  async function loadTemplates(): Promise<void> {
    const a = accountId;
    try {
      const state = await bridge.getTemplates(a);
      if (a === accountId) templateItems = state.templates;
    } catch {
      templateItems = [];
    }
  }

  $effect(() => {
    void accountId;
    void loadTemplates();
  });

  async function openTemplateMenu(kind: Template["kind"]) {
    if (templateMenu === kind) {
      templateMenu = null;
      return;
    }
    await loadTemplates();
    templateMenu = kind;
  }

  /** A template: the text at the cursor, the subject if there is none yet, the recipients added. */
  function insertTemplate(item: Template) {
    templateMenu = null;
    if (!editor) return;
    if (item.kind === "template") {
      if (item.subject !== "" && subject.trim() === "") subject = item.subject;
      to = mergeAddresses(to, item.to);
      cc = mergeAddresses(cc, item.cc);
      bcc = mergeAddresses(bcc, item.bcc);
      if (item.cc !== "" || item.bcc !== "") showCopies = true;
    }
    editor.chain().focus().insertContent(item.html).run();
    changed();
  }

  /** What typing a trigger and a space inserts. */
  const triggerText = $derived(
    new Map(
      templateItems
        .filter((t) => t.kind === "quick-text" && t.trigger)
        .map((t) => [(t.trigger ?? "").toLowerCase(), t] as const),
    ),
  );

  /**
   * The first character typed inside the original of a reply or forward starts
   * a comment (card ux-93): it gets the author's name in brackets, if asked
   * for, and the comment colour; what follows continues it. Returns whether
   * it handled the input.
   */
  function commentInput(from: number, to: number, text: string): boolean {
    if (!editor || !comment || !isReply || !marksComments(comment) || text === "") return false;
    const { doc, storedMarks } = editor.state;
    let rule = -1;
    doc.forEach((node, offset) => {
      if (rule < 0 && node.type.name === "horizontalRule") rule = offset;
    });
    if (rule < 0 || from <= rule) return false;
    const place = doc.resolve(from);
    const name = identities.find((i) => i.id === identityId)?.name ?? null;
    const label = commentLabel(comment, name);
    const marks = storedMarks ?? place.marks();
    const coloured = comment.colour !== null && marks.some((m) => m.type.name === "textStyle" && m.attrs.color === comment.colour);
    const before = place.parent.textBetween(0, place.parentOffset, undefined, "\ufffc");
    if (coloured || (label !== "" && before.includes(label))) return false;
    const start = commentStart(comment, name, text);
    editor
      .chain()
      .focus()
      .insertContentAt(
        { from, to },
        { type: "text", text: start.text, ...(start.colour ? { marks: [{ type: "textStyle", attrs: { color: start.colour } }] } : {}) },
      )
      .run();
    return true;
  }

  /** A trigger typed before this space becomes its quick text. */
  function expandTrigger(from: number, text: string): boolean {
    if (!editor || text !== " " || triggerText.size === 0) return false;
    const place = editor.state.doc.resolve(from);
    const before = place.parent.textBetween(0, place.parentOffset, undefined, "\ufffc");
    const hit = findTrigger(before, [...triggerText.keys()]);
    const item = hit === null ? undefined : triggerText.get(hit.toLowerCase());
    if (!hit || !item) return false;
    editor.chain().focus().deleteRange({ from: from - hit.length, to: from }).insertContent(item.html).run();
    changed();
    return true;
  }

  /** The body as the message holds it now, without the signature this composer inserted. */
  function bodyWithoutSignature(): string {
    if (!editor) return "";
    const content = editor.getJSON().content ?? [];
    const at = inserted ? findRun(content, inserted) : -1;
    if (!inserted || at < 0) return bodyForTemplate(editor.getHTML());
    const scratch = new Editor({
      injectCSS: false,
      extensions: editorExtensions(),
      content: { type: "doc", content: [...content.slice(0, at), ...content.slice(at + inserted.length)] },
    });
    const html = bodyForTemplate(scratch.getHTML());
    scratch.destroy();
    return html;
  }

  async function saveAsTemplate(name: string) {
    saveAsBusy = true;
    saveAsError = null;
    try {
      await bridge.saveTemplate(accountId, null, {
        kind: "template",
        name: name.trim(),
        subject,
        html: bodyWithoutSignature(),
        to,
        cc,
        bcc,
        trigger: null,
      });
      savingAsTemplate = false;
      status = "Saved as a template";
    } catch (e) {
      saveAsError = e instanceof Error ? e.message : String(e);
    } finally {
      saveAsBusy = false;
    }
  }

  let dirty = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let saving: Promise<void> | null = null;
  let status = $state<string | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let attachments = $state<DraftAttachment[]>([]);
  /** Images on their way into the store, one chip each with a progress bar. */
  let pending = $state<Pending[]>([]);
  let pendingKey = 0;
  /** Small previews of the images added in this session, by attachment name (data: URLs; the CSP allows no blob:). */
  let thumbs = $state<Record<string, string>>({});
  let imageInput = $state<HTMLInputElement | null>(null);
  let dropping = $state(false);
  /** Files that are not pictures are held over the composer (card ux-92). */
  let droppingFiles = $state(false);

  /** Reads an image for its preview; a failure only means no preview. */
  function preview(file: File): Promise<string | null> {
    return new Promise((resolve) => {
      const reader = new FileReader();
      reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : null);
      reader.onerror = () => resolve(null);
      reader.readAsDataURL(file);
    });
  }

  /**
   * Places pasted, dropped or inserted pictures in the body at `at` (the
   * selection when absent) as `data:` pictures; the core sends them as inline
   * `cid:` parts (card p4-18). A picture over the body's limits is added as
   * an attachment instead, through the draft-attachment path, and says so.
   */
  async function insertPictures(files: File[], at?: number) {
    error = null;
    for (const file of files) {
      const problem = bodyPictureProblem(editor?.getHTML() ?? "", file.type, file.size);
      if (problem !== null) {
        if (isSupportedImage(file.type)) {
          await addImageAttachment(file);
          status = `${file.name || "The picture"} is too large to place in the message, so it was attached instead.`;
        } else {
          error = problem;
        }
        continue;
      }
      try {
        const src = dataUrl(file.type, new Uint8Array(await file.arrayBuffer()));
        if (!editor) return;
        const node = { type: "image", attrs: { src, alt: null } };
        const chain = editor.chain().focus();
        if (at === undefined) chain.insertContent(node).run();
        else chain.insertContentAt(at, node).run();
        at = undefined;
      } catch (e) {
        error = e instanceof Error ? e.message : String(e);
      }
    }
  }

  /** Adds one picture as an attachment of the draft, with a chip and its preview. */
  async function addImageAttachment(file: File) {
    const name = imageName(file.type, file.name, [...attachments.map((a) => a.name), ...pending.map((p) => p.name)]);
    if (name === null) return;
    const key = ++pendingKey;
    pending = startPending(pending, key, name, file.size);
    try {
      const [bytes, thumb] = await Promise.all([file.arrayBuffer(), preview(file)]);
      attachments = await bridge.attachImage(draftId, name, new Uint8Array(bytes));
      if (thumb) thumbs[name] = thumb;
      pending = finishPending(pending, key);
    } catch (e) {
      pending = failPending(pending, key, e instanceof Error ? e.message : String(e));
    }
  }

  /** Adds one file of any type as an attachment of the draft, with a chip (card ux-92). */
  async function addFileAttachment(file: File) {
    const name = file.name.trim() === "" ? "attachment" : file.name;
    const key = ++pendingKey;
    pending = startPending(pending, key, name, file.size);
    try {
      const bytes = await file.arrayBuffer();
      attachments = await bridge.attachFileData(draftId, name, new Uint8Array(bytes));
      pending = finishPending(pending, key);
    } catch (e) {
      pending = failPending(pending, key, e instanceof Error ? e.message : String(e));
    }
  }

  /** The files of a paste or drop that are not pictures for the body; they become attachments. */
  function otherFiles(items: Iterable<{ kind: string; type: string; getAsFile(): File | null }>): File[] {
    const found: File[] = [];
    for (const item of items) {
      if (item.kind !== "file" || isSupportedImage(item.type)) continue;
      const file = item.getAsFile();
      if (file) found.push(file);
    }
    return found;
  }

  async function addFileAttachments(files: File[]) {
    error = null;
    for (const file of files) await addFileAttachment(file);
  }

  function pasted(event: ClipboardEvent) {
    const items = Array.from(event.clipboardData?.items ?? []);
    const files = imageFiles(items);
    const others = otherFiles(items);
    if (files.length === 0 && others.length === 0) return;
    event.preventDefault();
    if (files.length > 0) void insertPictures(files);
    if (others.length > 0) void addFileAttachments(others);
  }

  /** A browser's drop of files that are not pictures anywhere on the composer (the desktop shell reports its own, see `attachmentDrop`). */
  function filesDragged(event: DragEvent) {
    if (Array.from(event.dataTransfer?.items ?? []).some((i) => i.kind === "file" && !isSupportedImage(i.type))) {
      event.preventDefault();
      droppingFiles = true;
    }
  }

  function filesDropped(event: DragEvent) {
    droppingFiles = false;
    const files = Array.from(event.dataTransfer?.files ?? []).filter((f) => !isSupportedImage(f.type));
    if (files.length === 0) return;
    event.preventDefault();
    void addFileAttachments(files);
  }

  /** Files other than pictures the desktop shell attached after a drop (card ux-92). */
  function attachmentDrop(event: AttachmentDropEvent) {
    if (event.type === "over") {
      droppingFiles = true;
      return;
    }
    droppingFiles = false;
    if (event.type === "attached") {
      // A drop that attached nothing sends an empty list; the shown one stays.
      if (event.attachments.length > 0) attachments = event.attachments;
      error = event.failed.length > 0 ? event.failed.join(" ") : null;
    }
  }

  function dropped(event: DragEvent) {
    dropping = false;
    const files = Array.from(event.dataTransfer?.files ?? []).filter((f) => isSupportedImage(f.type));
    if (files.length === 0) return;
    event.preventDefault();
    const at = editor?.view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos;
    void insertPictures(files, at);
  }

  function dragged(event: DragEvent) {
    const files = Array.from(event.dataTransfer?.items ?? []);
    if (files.some((i) => i.kind === "file" && isSupportedImage(i.type))) {
      event.preventDefault();
      dropping = true;
    }
  }

  async function popOut() {
    if (busy || !onpopout) return;
    busy = true;
    const ok = await save();
    busy = false;
    if (ok) onpopout(draftId);
    else error = "The draft could not be saved, so it was not moved to a window. Fix the fields above, or discard the draft.";
  }

  /** Closes the composer as the Close button does; a composer window calls this when the user closes it. */
  export function requestClose(): Promise<void> {
    return close();
  }

  async function attach() {
    error = null;
    try {
      attachments = await bridge.attachFiles(draftId);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  async function detach(id: number) {
    error = null;
    try {
      const name = attachments.find((a) => a.id === id)?.name;
      attachments = await bridge.removeAttachment(draftId, id);
      if (name) delete thumbs[name];
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  /** True when a point of the window (CSS pixels) is over the body. */
  function overBody(x: number, y: number): boolean {
    const r = editorElement?.getBoundingClientRect();
    return r !== undefined && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  }

  /** Pictures the desktop shell reports as dropped (card ux-30); see `onPictureDrop`. */
  function pictureDrop(event: PictureDropEvent) {
    if (event.type === "leave") {
      dropping = false;
      droppingFiles = false;
    } else if (event.type === "over") {
      // Over the body the body is outlined; anywhere else the whole composer is.
      dropping = overBody(event.x, event.y);
      droppingFiles = !dropping;
    } else {
      dropping = false;
      droppingFiles = false;
      if (!overBody(event.x, event.y)) {
        // Dropped on the header or the attachments (card ux-92): attached.
        for (const file of event.files) void addImageAttachment(file);
        return;
      }
      const at = editor?.view.posAtCoords({ left: event.x, top: event.y })?.pos;
      void insertPictures(event.files, at);
    }
  }

  let stopPictureDrop: (() => void) | undefined;
  let stopAttachmentDrop: (() => void) | undefined;
  let unmounted = false;

  onMount(() => {
    bridge
      .onPictureDrop(pictureDrop)
      .then((stop) => (unmounted ? stop() : (stopPictureDrop = stop)))
      .catch(() => {});
    bridge
      .onAttachmentDrop(attachmentDrop, () => draftId)
      .then((stop) => (unmounted ? stop() : (stopAttachmentDrop = stop)))
      .catch(() => {});
    // A forward that could not take every attachment of the original says so.
    if (draft.notice) error = draft.notice;
    bridge
      .listDraftAttachments(draftId)
      .then((list) => (attachments = list))
      .catch(() => {});
    if (!editorElement) return;
    editor = new Editor({
      element: editorElement,
      // The application's CSP allows no inline <style>; the styles are below.
      injectCSS: false,
      // The composer's picture has resize handles; the signature editor keeps the plain one (card ux-94).
      extensions: [...editorExtensions().filter((e) => e.name !== "image"), ResizablePicture, ComposerKeys.configure({ onLink: openLinkDialog })],
      content: draft.bodyHtml,
      // The webview's spell checker, in the language chosen in Settings (card p4-22).
      editorProps: {
        attributes: spellLanguage ? { spellcheck: "true", lang: spellLanguage } : { spellcheck: "true" },
        handleTextInput: (_view, from, to, text) => commentInput(from, to, text) || expandTrigger(from, text),
        // Word and Outlook markup goes before the editor parses a paste (card ux-94, D93).
        transformPastedHTML: (html) => cleanPastedHtml(html),
        handlePaste: (view, event) => notePaste(view.state.selection.from, event),
        handleDOMEvents: {
          mouseup: () => {
            paintSoon();
            return false;
          },
        },
      },
      onUpdate: () => changed(),
      onTransaction: ({ transaction }) => {
        editorVersion += 1;
        followSignature(transaction.mapping);
        trackPaste(transaction);
        // A selection the editor reads after the pointer was released (a double click).
        if (painter && transaction.selectionSet && !transaction.docChanged && pointerUpAt > 0) setTimeout(paintSelection, 0);
      },
    });
    freshDraft = draft.bodyHtml === "" || startsWithOriginal(draft.bodyHtml);
    placeSignature(freshDraft);
    opened = snapshot();
    openedSignature = inserted;
    editor.view.dispatch(editor.state.tr);
    if (draft.to === "") (document.getElementById("compose-to") as HTMLInputElement | null)?.focus();
    else editor.commands.focus("start");
  });

  onDestroy(() => {
    clearTimeout(timer);
    unmounted = true;
    stopPictureDrop?.();
    stopAttachmentDrop?.();
    // Leaving the composer any way (another message, Reply, New message)
    // keeps what was typed: the last changes are saved without waiting.
    if (dirty) {
      dirty = false;
      void bridge.saveDraft(draftId, fields()).catch(() => {});
    }
    editor?.destroy();
  });

  // ---- discard, signature menu, attachments (card ux-96) ----------------

  let askDiscard = $state(false);
  let freshDraft = false;
  /** The fields as the composer opened, to tell whether Discard has anything to lose. */
  let opened: DraftSnapshot | null = null;
  let openedSignature: JSONContent[] | null = null;

  function snapshot(): DraftSnapshot {
    return { to, cc, bcc, subject, attachments: attachments.length + pending.length, body: editor?.getJSON().content ?? [] };
  }

  /**
   * Where the signature sits in the document, as positions that follow the
   * user's edits, so the Signature menu replaces the block even after its
   * text was changed. Found again whenever the composer inserts a signature.
   */
  let sigRange: { from: number; to: number } | null = null;
  let sigRangeFor: JSONContent[] | null = null;

  function followSignature(mapping: { map: (pos: number, assoc?: number) => number }) {
    if (!editor) return;
    if (sigRangeFor !== inserted) {
      sigRangeFor = inserted;
      sigRange = null;
      if (inserted) {
        const content = editor.getJSON().content ?? [];
        const at = findRun(content, inserted);
        if (at >= 0) {
          const sizes: number[] = [];
          editor.state.doc.forEach((node) => sizes.push(node.nodeSize));
          sigRange = runRange(sizes, at, inserted.length);
        }
      }
      return;
    }
    if (sigRange) sigRange = { from: mapping.map(sigRange.from, -1), to: mapping.map(sigRange.to, 1) };
  }

  /** Which choice is in the message, for the check mark of the Signature menu. */
  let pickedSignature = $state<string | null>(null);
  let sigMenu = $state(false);
  const sigModel = $derived(signatureMenu(from, identityId, signaturePlacement === "new"));

  /** The key of the choice in the message now; read when the menu opens. */
  const signatureNow = () => currentChoice(pickedSignature, isReply, inserted !== null || sigRange !== null);

  /** The entry point of the Signature menu; the toolbar's Signature button calls it. */
  export function toggleSignatureMenu() {
    sigMenu = !sigMenu;
  }

  /**
   * Replaces the signature in the body with another, or removes it; a message
   * with none gets the signature where the default one goes: below the typed
   * text and above the original of a reply. Never adds a second one. One
   * editor step, so Undo brings the old one back.
   */
  function pickSignature(choice: SignatureChoice) {
    sigMenu = false;
    if (!editor) return;
    const nodes = signatureNodes(choice.html);
    followSignature({ map: (pos) => pos });
    const range = sigRange;
    const chain = editor.chain();
    if (range) {
      if (nodes.length > 0) chain.insertContentAt(range, nodes).run();
      else chain.deleteRange(range).run();
    } else if (nodes.length > 0) {
      const content = editor.getJSON().content ?? [];
      const original = isReply ? content.findIndex((n) => n.type === "horizontalRule") : -1;
      let at = editor.state.doc.content.size;
      if (original >= 0) {
        let pos = 0;
        editor.state.doc.forEach((node, _o, index) => {
          if (index < original) pos += node.nodeSize;
        });
        at = pos;
      }
      chain.insertContentAt(at, nodes).run();
    }
    inserted = nodes.length > 0 ? signatureNodes(choice.html) : null;
    sigRange = null;
    sigRangeFor = null;
    pickedSignature = choice.key === "none" ? null : choice.key;
    // Find the new block now, so the next pick replaces it.
    editor.view.dispatch(editor.state.tr);
    editor.commands.focus();
    changed();
  }

  /**
   * Show in message (screen `cmp-attach-picture`): the picture goes into the
   * body at the cursor, or at the end when the cursor is not in the body, as
   * a `data:` picture that the core sends as an inline `cid:` part, and the
   * file is no longer attached. A picture over the body's limits stays an
   * attachment.
   */
  async function showInMessage(file: DraftAttachment) {
    error = null;
    const type = pictureTypeOf(file.contentType, file.name);
    const problem = bodyPictureProblem(editor?.getHTML() ?? "", type, file.size);
    if (problem !== null) {
      error = "This picture is too large to show in the message. It stays attached.";
      return;
    }
    try {
      const bytes = await bridge.draftAttachmentData(draftId, file.id);
      if (!editor) return;
      const node = { type: "image", attrs: { src: dataUrl(type, bytes), alt: null } };
      const chain = editor.chain();
      if (editor.isFocused) chain.focus().insertContent(node).run();
      else chain.insertContentAt(editor.state.doc.content.size, node).run();
      await detach(file.id);
      changed();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  // ---- signature --------------------------------------------------------

  /**
   * The signature this composer put into the editor, as the editor's own
   * nodes. It may be swapped when From changes only while the editor still
   * holds exactly these nodes.
   */
  let inserted: JSONContent[] | null = null;

  /**
   * The signature this draft gets from an identity: the one for new messages,
   * or for a reply or forward the identity's reply choice (card p2-sig-01).
   */
  function signatureOf(id: number | null): JSONContent[] {
    const identity = identities.find((i) => i.id === id);
    return signatureNodes(signatureFor(identity, isReply, signaturePlacement === "new"));
  }

  function setNodes(nodes: JSONContent[]) {
    editor?.commands.setContent({ type: "doc", content: nodes }, { emitUpdate: false });
  }

  /**
   * Opens a fresh draft with an empty line and the signature below it, so the
   * cursor is above the signature (and above the quote of a reply). For a
   * draft that was saved before, only notes a signature that is already there
   * and still equals the identity's, so that it can be swapped.
   */
  function placeSignature(fresh: boolean) {
    if (!editor) return;
    const nodes = signatureOf(identityId);
    if (fresh) {
      // A reply or forward starts with the original's block (card ux-91):
      // the empty line and the signature go above it.
      const body = editor.getJSON().content ?? [];
      if (nodes.length > 0 || !isBlank(body)) setNodes(freshNodes(nodes, body));
      if (nodes.length > 0) inserted = nodes;
    } else if (findRun(editor.getJSON().content ?? [], nodes) >= 0) {
      inserted = nodes;
    }
  }

  /**
   * From changed: swap the signature; an identity of another account moves
   * the draft there (card ux-10).
   */
  function fromPicked(key: string) {
    const picked = chooseFrom(key, from, identityId);
    identityId = picked.identityId;
    onBehalfOf = picked.onBehalfOf;
    fromChanged();
  }

  function fromChanged() {
    swapSignature();
    const target = accountOf(from, identityId);
    if (target !== null && target !== accountId) {
      void moveTo(target);
      return;
    }
    committedIdentity = identityId;
    committedBehalf = onBehalfOf;
    changed();
  }

  /**
   * Moves the draft with the composer's current fields, so nothing typed is
   * lost. Saves, sends and other moves wait for it. If it fails, From and
   * the signature go back.
   */
  async function moveTo(target: number) {
    clearTimeout(timer);
    if (saving) await saving;
    moving = true;
    busy = true;
    error = null;
    const run = bridge
      .moveDraft(draftId, target, fields())
      .then((moved) => {
        draftId = moved.id;
        accountId = moved.accountId;
        committedIdentity = identityId;
        committedBehalf = onBehalfOf;
        dirty = false;
        status = `Draft saved ${new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
        onmoved?.(moved);
      })
      .catch((e: unknown) => {
        identityId = committedIdentity;
        onBehalfOf = committedBehalf;
        swapSignature();
        error = `The message was not moved to that account: ${e instanceof Error ? e.message : String(e)}`;
      });
    saving = run;
    await run;
    saving = null;
    moving = false;
    busy = false;
  }

  /** Swaps an untouched signature for the current identity's, or adds one to a still empty message. */
  function swapSignature() {
    if (!editor) return;
    const next = signatureOf(identityId);
    const content = editor.getJSON().content ?? [];
    if (inserted) {
      const at = findRun(content, inserted);
      if (at < 0) {
        // The user edited the signature: it is theirs now.
        inserted = null;
        return;
      }
      setNodes([...content.slice(0, at), ...next, ...content.slice(at + inserted.length)]);
      inserted = next.length > 0 ? next : null;
    } else if (isBlank(content) && next.length > 0) {
      setNodes([{ type: "paragraph" }, ...next]);
      inserted = next;
    }
  }

  /**
   * The body to save and send: the editor's HTML with the default font
   * written on the text that has none of its own (card ux-93). A default that
   * is the default adds nothing.
   */
  function bodyOut(): string {
    if (!editor) return "";
    if (!defaultFont || isDefaultFont(defaultFont)) return editor.getHTML();
    const doc = editor.getJSON();
    const scratch = new Editor({
      injectCSS: false,
      extensions: editorExtensions(),
      content: { ...doc, content: withDefaultFont(doc.content ?? [], defaultFont) },
    });
    const html = scratch.getHTML();
    scratch.destroy();
    return html;
  }

  function fields(): DraftFields {
    return {
      identityId,
      to,
      cc,
      bcc,
      subject,
      bodyHtml: bodyOut(),
      receipts: { read: receipts.read, delivery: receipts.delivery && deliveryOffered },
      importance,
      onBehalfOf,
      ...(quoteMoved ? { dropQuote: true } : {}),
    };
  }

  /** What the three recipient fields share (card ux-95). */
  const fieldProps = $derived({
    external: isExternal,
    oncheck: () => void runNameCheck(null),
    onwantcopies: () => (showCopies = true),
    oncontact: oncontact ? (name: string | null, email: string, contactId: number | null) => oncontact(accountId, name, email, contactId) : undefined,
  });

  /**
   * "Edit original" confirmed (card ux-91, D89): the original's body, made
   * ready for the editor by the core, goes to the end of the message with
   * the cursor at its start, and the draft is saved at once without its
   * quote.
   */
  async function editOriginal() {
    askEditOriginal = false;
    if (!editor || draft.quoteEditable == null) return;
    const at = editor.state.doc.content.size;
    editor.chain().insertContentAt(at, draft.quoteEditable).focus(at + 1).scrollIntoView().run();
    quoteMoved = true;
    dirty = true;
    await save();
  }

  function changed() {
    dirty = true;
    status = null;
    clearTimeout(timer);
    timer = setTimeout(() => void save(), AUTOSAVE_MS);
  }

  /** Saves if something changed. A half-typed address is not an error yet. */
  async function save(): Promise<boolean> {
    clearTimeout(timer);
    if (saving) await saving;
    if (!dirty) return true;
    dirty = false;
    let ok = true;
    saving = bridge
      .saveDraft(draftId, fields())
      .then(() => {
        status = `Draft saved ${new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
      })
      .catch((e: unknown) => {
        dirty = true;
        ok = false;
        status = `Not saved: ${e instanceof Error ? e.message : String(e)}`;
      });
    await saving;
    saving = null;
    return ok;
  }

  /** The Send menu (card p4-13): the arrow beside Send. */
  let sendMenu = $state(false);
  let sendLater = $state(false);
  /** The longest the account's server holds a message, in seconds; null when it cannot. */
  let holdLimit = $state<number | null>(null);
  $effect(() => {
    const a = accountId;
    bridge
      .delayedSendLimit(a)
      .then((v) => (holdLimit = typeof v === "number" ? v : null))
      .catch(() => (holdLimit = null));
  });

  /**
   * Sends now, after the undo delay of the settings, or at `sendAt` (seconds
   * since the epoch). Asks first when the text mentions an attachment and
   * none is attached, unless `checked` (card p4-22).
   */
  async function send(sendAt?: number, checked = false) {
    if (busy) return;
    if (!checked && !(await runNameCheck({ sendAt }))) {
      sendMenu = false;
      sendLater = false;
      return;
    }
    if (
      !checked &&
      shouldWarn({
        body: editor?.getText({ blockSeparator: "\n" }) ?? "",
        subject,
        isReply,
        attachments: attachments.length + pending.length,
      })
    ) {
      sendMenu = false;
      sendLater = false;
      attachQuestion = { sendAt };
      void tick().then(() => attachQuestionAnchor?.focus());
      return;
    }
    attachQuestion = null;
    busy = true;
    sendMenu = false;
    sendLater = false;
    error = null;
    clearTimeout(timer);
    if (saving) await saving;
    try {
      let undo = 0;
      try {
        undo = loadPrefs(() => localStorage).undoSend;
      } catch {
        // Storage is a convenience; without it Send is immediate.
      }
      const release = sendAt ?? undoReleaseTime(undo, Date.now());
      await bridge.sendDraft(draftId, fields(), release);
      dirty = false;
      onclose("sent");
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  async function close() {
    if (busy) return;
    busy = true;
    const ok = await save();
    busy = false;
    if (ok) onclose("closed");
    else error = "The draft could not be saved. Fix the fields above, or discard the draft.";
  }

  /** Discard asks first when the draft holds something the user added (card ux-96, screen `cmp-discard-confirm`). */
  function discard() {
    if (busy) return;
    if (opened !== null && needsDiscardConfirm({ fresh: freshDraft, initial: opened, now: snapshot(), initialSignature: openedSignature, signature: inserted })) {
      askDiscard = true;
      return;
    }
    void discardNow();
  }

  async function discardNow() {
    askDiscard = false;
    if (busy) return;
    busy = true;
    clearTimeout(timer);
    if (saving) await saving;
    try {
      await bridge.discardDraft(draftId);
      dirty = false;
      onclose("discarded");
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      busy = false;
    }
  }

  /** Cmd/Ctrl+S (card ux-24): saves now and says so, also when nothing was left to save. */
  async function saveNow() {
    if (busy) return;
    if (await save()) status = `Draft saved ${new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
  }

  const inEditor = (t: EventTarget | null) => t instanceof Element && t.closest(".ProseMirror") !== null;

  /** The "Select recipients" dialog (card ux-25, D70); the field of the clicked label is where it adds by default. */
  let picker = $state<{ box: PickerBox; opener: HTMLElement | null } | null>(null);

  function openPicker(box: PickerBox) {
    picker = { box, opener: document.activeElement instanceof HTMLElement ? document.activeElement : null };
  }

  function closePicker() {
    const opener = picker?.opener;
    picker = null;
    void tick().then(() => opener?.focus());
  }

  function applyPicker(boxes: Record<PickerBox, Recipient[]>) {
    const merge = (value: string, add: Recipient[]) => formatRecipients(addRecipients(parseRecipients(value), add));
    if (boxes.to.length > 0) to = merge(to, boxes.to);
    if (boxes.cc.length > 0) {
      cc = merge(cc, boxes.cc);
      showCopies = true;
    }
    if (boxes.bcc.length > 0) {
      bcc = merge(bcc, boxes.bcc);
      showCopies = true;
    }
    changed();
    closePicker();
  }

  function keydown(event: KeyboardEvent) {
    const action = shortcutFor(event, IS_MAC);
    if (event.code === "KeyV" && (event.metaKey || event.ctrlKey) && event.altKey && event.shiftKey && inEditor(event.target)) {
      // Keep text only for the paste this key starts (card ux-94); the paste itself is the webview's.
      plainNext = true;
      setTimeout(() => (plainNext = false), 1000);
    }
    if (action === "closeComposer" && painter !== null) {
      event.preventDefault();
      stopPainter();
      return;
    }
    if (action === "addressBook") {
      event.preventDefault();
      openPicker("to");
    } else if (action === "send") {
      event.preventDefault();
      void send();
    } else if (action === "saveDraft") {
      event.preventDefault();
      void saveNow();
    } else if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "j") {
      // Quick text (card ux-57); Mod+Shift+J is Justify.
      event.preventDefault();
      void openTemplateMenu("quick-text");
    } else if (action === "closeComposer" && escapeCloses && (!event.defaultPrevented || inEditor(event.target))) {
      // Escape closes what is open inside first (the suggestions, the link
      // field and the Send menu prevent or stop it themselves), then the
      // composer. The editor's own Escape (ProseMirror's "select the parent
      // node") marks every Escape handled, so it does not count.
      event.preventDefault();
      if (sendMenu) sendMenu = false;
      else if (attachQuestion) attachQuestion = null;
      else void close();
    }
  }

  function active(name: string): boolean {
    void editorVersion;
    return editor?.isActive(name) ?? false;
  }

  /** A style of the text at the cursor. */
  function styleValue(key: "color" | "fontSize" | "fontFamily" | "backgroundColor"): string | null {
    void editorVersion;
    const value = editor?.getAttributes("textStyle")[key];
    return typeof value === "string" && value !== "" ? value : null;
  }

  /** The font the toolbar shows at the cursor; text with none of its own shows the default (card ux-93). */
  function fontSelectValue(): string {
    const own = styleValue("fontFamily");
    if (own === SYSTEM_FONT_STACK) return "";
    return fontLabel(own) ?? defaultFont?.family ?? "";
  }

  /** "System font" removes the font, or, under another default, writes the system font list. */
  function systemFontChoice(): string | null {
    return defaultFont?.family ? SYSTEM_FONT_STACK : null;
  }

  function setStyle(change: Parameters<typeof applyTextStyle>[1]) {
    if (editor) applyTextStyle(editor, change);
  }

  function aligned(align: Alignment): boolean {
    void editorVersion;
    if (!editor) return false;
    const current = editor.getAttributes("paragraph")["textAlign"] ?? editor.getAttributes("heading")["textAlign"] ?? null;
    return current === align || (align === "left" && current === null);
  }

  function canHistory(which: "undo" | "redo"): boolean {
    void editorVersion;
    return editor?.can()[which]() ?? false;
  }

  function inTable(): boolean {
    void editorVersion;
    return editor?.isActive("table") ?? false;
  }

  // ---- toolbar fit and menus (card ux-94, D93) ------------------------------------------

  let toolbarElement: HTMLDivElement | undefined = $state();
  /** The toolbar's width, padding included; very wide until it is measured. */
  let toolbarWidth = $state(10_000);
  /** Groups moved into More because the toolbar is too narrow. */
  const folded = $derived(foldedGroups(toolbarWidth, inTable()));
  const TOOLBAR_VARS = `--tb-pad: ${TOOLBAR.padding}px; --tb-gap: ${TOOLBAR.gap}px; --tb-btn: ${TOOLBAR.button}px; --tb-wide: ${TOOLBAR.wide}px; --tb-sep: ${TOOLBAR.sep}px; --tb-styles: ${TOOLBAR.styles}px; --tb-font: ${TOOLBAR.font}px; --tb-size: ${TOOLBAR.size}px`;

  $effect(() => {
    const el = toolbarElement;
    if (!el) return;
    const measure = () => (toolbarWidth = el.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  });

  /** The one open menu of the toolbar, the picture bar or the paste options. */
  let menu = $state<{ x: number; y: number; label: string; items: MenuItem[] } | null>(null);

  function openMenu(anchor: HTMLElement, label: string, items: MenuItem[]) {
    const r = anchor.getBoundingClientRect();
    menu = { x: r.left, y: r.bottom + 2, label, items };
  }

  /** Runs a menu's command after closing the menu, with the editor focused again. */
  function pick(run: () => void): () => void {
    return () => {
      menu = null;
      run();
    };
  }

  const key = (k: string, extra: { shift?: boolean; ctrl?: boolean } = {}) => bindingLabel({ key: k, mod: true, ...extra }, IS_MAC);

  type ParagraphStyle = "normal" | "h1" | "h2" | "h3" | "quote";
  const STYLES: ReadonlyArray<{ id: ParagraphStyle; label: string }> = [
    { id: "normal", label: "Normal" },
    { id: "h1", label: "Heading 1" },
    { id: "h2", label: "Heading 2" },
    { id: "h3", label: "Heading 3" },
    { id: "quote", label: "Quote" },
  ];

  function paragraphStyle(): ParagraphStyle {
    void editorVersion;
    if (!editor) return "normal";
    for (const level of [1, 2, 3] as const) if (editor.isActive("heading", { level })) return `h${level}`;
    return editor.isActive("blockquote") ? "quote" : "normal";
  }

  function setParagraphStyle(id: ParagraphStyle) {
    if (!editor) return;
    const inQuote = editor.isActive("blockquote");
    const chain = editor.chain().focus();
    if (inQuote && id !== "quote") chain.lift("blockquote");
    if (id === "h1" || id === "h2" || id === "h3") chain.setHeading({ level: Number(id[1]) as 1 | 2 | 3 });
    else chain.setParagraph();
    if (id === "quote" && !inQuote) chain.wrapIn("blockquote");
    chain.run();
  }

  function currentAlignment(): Alignment {
    return ALIGNMENTS.find((a) => aligned(a.value))?.value ?? "left";
  }

  function alignItems(): MenuItem[] {
    return ALIGNMENTS.map((a) => ({
      label: a.label,
      icon: a.icon,
      hint: key(a.key.toLowerCase(), { shift: true }),
      checked: aligned(a.value),
      radio: true,
      onselect: pick(() => editor?.chain().focus().setAlignment(a.value === "left" ? null : a.value).run()),
    }));
  }

  function tableItems(): MenuItem[] {
    const run = (f: (c: ReturnType<Editor["chain"]>) => ReturnType<Editor["chain"]>) => pick(() => editor && f(editor.chain().focus()).run());
    return [
      { label: "Add row", onselect: run((c) => c.addRowAfter()) },
      { label: "Add column", onselect: run((c) => c.addColumnAfter()) },
      { label: "Delete row", separator: true, onselect: run((c) => c.deleteRow()) },
      { label: "Delete column", onselect: run((c) => c.deleteColumn()) },
      { label: "Delete table", danger: true, onselect: run((c) => c.deleteTable()) },
    ];
  }

  function insertTable() {
    editor?.chain().focus().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run();
  }

  /** More's menu: its own items and the groups that did not fit, in the order of the bar. */
  function moreItems(): MenuItem[] {
    const font = fontSelectValue();
    const size = sizeValue(styleValue("fontSize"), defaultSize);
    const style = paragraphStyle();
    const item = (id: MoreItem): MenuItem => {
      switch (id) {
        case "styles":
          return {
            label: "Styles",
            onselect: () => {},
            submenu: STYLES.map((s) => ({ label: s.label, preview: s.id, checked: s.id === style, radio: true, onselect: pick(() => setParagraphStyle(s.id)) })),
          };
        case "font":
          return {
            label: "Font",
            onselect: () => {},
            submenu: FONT_FAMILIES.map((f) => ({ label: f.label, checked: (f.value ?? "") === font, radio: true, onselect: pick(() => setStyle({ fontFamily: f.value ?? systemFontChoice() })) })),
          };
        case "size":
          return {
            label: "Font size",
            onselect: () => {},
            submenu: sizeOptions(styleValue("fontSize"), defaultSize).map((n) => ({ label: String(n), checked: n === size, radio: true, onselect: pick(() => setStyle({ fontSize: sizeStyle(n, defaultSize) })) })),
          };
        case "strike":
          return { label: "Strikethrough", icon: "strike", hint: key("x", { shift: true }), onselect: pick(() => editor?.chain().focus().toggleStrike().run()) };
        case "clear":
          return { label: "Clear formatting", icon: "clearFormat", hint: key("\\"), onselect: pick(() => editor && clearFormatting(editor)) };
        case "painter":
          return { label: painter ? "Format painter (keep on)" : "Format painter", icon: "painter", onselect: pick(startPainter) };
        case "outdent":
          return { label: "Decrease indent", icon: "outdent", hint: key("["), onselect: pick(() => editor?.chain().focus().outdent().run()) };
        case "indent":
          return { label: "Increase indent", icon: "indent", hint: key("]"), onselect: pick(() => editor?.chain().focus().indent().run()) };
        case "insertTable":
          return { label: "Insert a table", icon: "table", disabled: inTable(), onselect: pick(insertTable) };
        case "tableMenu":
          return { label: "Table", icon: "table", onselect: () => {}, submenu: tableItems() };
        case "hr":
          return { label: "Horizontal line", icon: "horizontalLine", onselect: pick(() => editor?.chain().focus().setHorizontalRule().run()) };
        case "emoji":
          return { label: "Emoji", icon: "emoji", hint: IS_MAC ? key("Space", { ctrl: true }) : undefined, onselect: pick(() => void openEmoji()) };
        case "template":
          return { label: "Insert template", icon: "template", disabled: busy || draft.sending, onselect: pick(() => void openTemplateMenu("template")) };
        case "quickText":
          return { label: "Quick text", icon: "quickText", hint: key("j"), disabled: busy || draft.sending, onselect: pick(() => void openTemplateMenu("quick-text")) };
        case "signature":
          return { label: "Signature", icon: "signature", disabled: busy || draft.sending, onselect: () => (sigMenu = true) };
      }
    };
    return moreSections(folded, inTable()).flatMap((section, i) => section.map((id, k) => ({ ...item(id), separator: i > 0 && k === 0 })));
  }

  // ---- format painter --------------------------------------------------------------

  /** The copied formatting while the painter is on; `sticky` keeps it on until Escape. */
  let painter = $state<{ format: CopiedFormat; sticky: boolean } | null>(null);
  const PAINTER_NOTE = "Select text to apply the formatting. Press Escape to stop.";

  function startPainter() {
    if (!editor) return;
    if (painter) painter = { ...painter, sticky: true };
    else painter = { format: copyFormat(editor), sticky: false };
    status = PAINTER_NOTE;
    editor.commands.focus();
  }

  function stopPainter() {
    painter = null;
    if (status === PAINTER_NOTE) status = null;
  }

  /** When the pointer was last released in the editor; a selection made just after is the painter's target. */
  let pointerUpAt = 0;

  /** The pointer was released in the editor: the selection it made, now or as the editor reads it, gets the formatting. */
  function paintSoon() {
    if (!painter) return;
    pointerUpAt = Date.now();
    setTimeout(paintSelection, 0);
  }

  function paintSelection() {
    if (!editor || !painter || editor.state.selection.empty || Date.now() - pointerUpAt > 600) return;
    pointerUpAt = 0;
    if (pasteFormat(editor, painter.format) && !painter.sticky) stopPainter();
  }

  // ---- link dialog --------------------------------------------------------------------

  let linkDialog = $state<{ text: string; href: string; editing: boolean } | null>(null);

  function openLinkDialog() {
    if (!editor) return;
    const href = editor.getAttributes("link")["href"];
    const editing = typeof href === "string";
    // The whole link is what the dialog changes.
    if (editing) editor.chain().extendMarkRange("link").run();
    const { from, to } = editor.state.selection;
    linkDialog = { text: editor.state.doc.textBetween(from, to, " "), href: editing ? href : "", editing };
  }

  function saveLink(text: string, href: string) {
    linkDialog = null;
    if (!editor) return;
    const { from, to } = editor.state.selection;
    const current = editor.state.doc.textBetween(from, to, " ");
    const shown = text.trim() === "" ? href : text;
    const chain = editor.chain().focus();
    if (from !== to && shown === current) chain.setLink({ href });
    else chain.insertContentAt({ from, to }, { type: "text", text: shown, marks: [{ type: "link", attrs: { href } }] });
    chain.run();
  }

  function removeLink() {
    linkDialog = null;
    editor?.chain().focus().extendMarkRange("link").unsetLink().run();
  }

  // ---- paste options -------------------------------------------------------------------

  type PasteChoice = "source" | "match" | "text";
  /** The clipboard of a paste the editor is about to make. */
  let pendingPaste: { start: number; html: string; text: string } | null = null;
  /** The last paste of formatted content, while its options are offered. */
  let pasteInfo = $state<{ from: number; to: number; html: string; text: string; choice: PasteChoice } | null>(null);
  /** Option+Shift+Cmd+V was pressed: the next paste keeps text only. */
  let plainNext = false;

  function notePaste(start: number, event: ClipboardEvent): boolean {
    const html = event.clipboardData?.getData("text/html") ?? "";
    const text = event.clipboardData?.getData("text/plain") ?? "";
    if (plainNext && text !== "" && editor) {
      plainNext = false;
      pendingPaste = null;
      editor.chain().focus().insertContent(textParagraphs(text)).run();
      return true;
    }
    pendingPaste = html.trim() === "" ? null : { start, html, text };
    return false;
  }

  function trackPaste(tr: Editor["state"]["tr"]) {
    if (tr.getMeta("paste") && pendingPaste) {
      const from = tr.mapping.map(pendingPaste.start, -1);
      pasteInfo = { from, to: tr.selection.to, html: pendingPaste.html, text: pendingPaste.text, choice: "source" };
      pendingPaste = null;
    } else if (pasteInfo && !tr.getMeta("pasteOption") && (tr.docChanged || (tr.selectionSet && tr.selection.to !== pasteInfo.to))) {
      pasteInfo = null;
    }
  }

  function applyPaste(choice: PasteChoice) {
    const info = pasteInfo;
    if (!editor || !info) return;
    const before = editor.state.doc.content.size;
    const content = choice === "text" ? textParagraphs(info.text) : cleanPastedHtml(info.html);
    let end = info.to;
    editor
      .chain()
      .focus()
      // Each choice is an Undo step of its own, even right after the paste.
      .command(({ tr }) => {
        closeHistory(tr);
        return true;
      })
      .insertContentAt({ from: info.from, to: info.to }, content)
      .command(({ tr, state }) => {
        end = info.to + tr.doc.content.size - before;
        const textStyle = state.schema.marks["textStyle"];
        if (choice === "match" && textStyle) tr.removeMark(info.from, end, textStyle);
        tr.setSelection(TextSelection.create(tr.doc, end));
        tr.setMeta("pasteOption", true);
        return true;
      })
      .run();
    pasteInfo = { ...info, to: end, choice };
  }

  /** Where the Paste options button sits: after the end of the pasted content, in window coordinates. */
  function pasteButtonAt(): { left: number; top: number } | null {
    void editorVersion;
    void scrollTick;
    if (!editor || !pasteInfo) return null;
    try {
      const c = editor.view.coordsAtPos(pasteInfo.to);
      return { left: c.right + 4, top: c.top - 3 };
    } catch {
      return null;
    }
  }

  function pasteItems(): MenuItem[] {
    const choice = pasteInfo?.choice;
    const item = (id: PasteChoice, label: string, hint?: string): MenuItem => ({ label, hint, checked: choice === id, radio: true, onselect: pick(() => applyPaste(id)) });
    return [
      item("source", "Keep source formatting"),
      item("match", "Match destination formatting"),
      item("text", "Keep text only", bindingLabel({ key: "v", mod: true, alt: true, shift: true }, IS_MAC)),
    ];
  }

  // ---- pictures ------------------------------------------------------------------------

  /** Bumped when the editor scrolls, so the floating picture bar and paste button follow. */
  let scrollTick = $state(0);

  function selectedPicture(): { pos: number; img: HTMLImageElement; alt: string | null } | null {
    void editorVersion;
    const sel = editor?.state.selection;
    if (!editor || !(sel instanceof NodeSelection) || sel.node.type.name !== "image") return null;
    const img = (editor.view.nodeDOM(sel.from) as HTMLElement | null)?.querySelector("img");
    if (!img) return null;
    const alt = sel.node.attrs["alt"];
    return { pos: sel.from, img, alt: typeof alt === "string" ? alt : null };
  }

  /** The picture bar's place: above the picture, or below it when there is no room above; never over it. */
  function pictureBarAt(img: HTMLImageElement): { left: number; top: number } {
    void scrollTick;
    const r = img.getBoundingClientRect();
    const top = editorElement?.getBoundingClientRect().top ?? 0;
    return { left: r.left, top: r.top - 40 >= top ? r.top - 40 : r.bottom + 8 };
  }

  /** The width a picture may take in the editor: its content box. */
  function fitWidth(): number {
    const pm = editorElement?.querySelector<HTMLElement>(".ProseMirror");
    if (!pm) return 600;
    const cs = getComputedStyle(pm);
    return Math.floor(pm.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight));
  }

  function setPictureAttrs(pos: number, change: Record<string, unknown>) {
    editor
      ?.chain()
      .focus()
      .command(({ tr }) => {
        const node = tr.doc.nodeAt(pos);
        if (!node) return false;
        tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...change });
        tr.setSelection(NodeSelection.create(tr.doc, pos));
        return true;
      })
      .run();
  }

  function sizeItems(pic: { pos: number; img: HTMLImageElement }): MenuItem[] {
    const natural = naturalSize(pic.img);
    const shown = { width: Math.round(pic.img.clientWidth), height: Math.round(pic.img.clientHeight) };
    const fit = fitWidth();
    const current = matchingPreset(shown, natural, fit);
    return PICTURE_PRESETS.map((p) => ({
      label: p.label,
      hint: p.share !== undefined ? `${p.share * 100}%` : p.id === "original" ? `${natural.width} × ${natural.height}` : undefined,
      checked: current === p.id,
      radio: true,
      onselect: pick(() => {
        const size = presetSize(p.id as PicturePreset, natural, fit);
        setPictureAttrs(pic.pos, { width: size.width, height: size.height });
      }),
    }));
  }

  let altDialog = $state<{ pos: number; alt: string | null } | null>(null);

  // ---- emoji -----------------------------------------------------------------------------

  /** Opens the system's emoji picker (D93); where the shell has none, says which key opens it. */
  async function openEmoji() {
    editor?.commands.focus();
    const shown = await bridge.showCharacterPalette().catch(() => false);
    if (shown) return;
    status = IS_MAC
      ? "Press Control-Command-Space to open Emoji & Symbols."
      : /Win/.test(navigator.platform)
        ? "Press the Windows logo key and period (.) to open the emoji panel."
        : "Use your system's emoji picker to insert emoji.";
  }

  const MOD = IS_MAC ? "Cmd" : "Ctrl";
  const ALIGNMENTS: ReadonlyArray<{ value: Alignment; label: string; icon: "alignLeft" | "alignCenter" | "alignRight" | "alignJustify"; key: string }> = [
    { value: "left", label: "Align left", icon: "alignLeft", key: "L" },
    { value: "center", label: "Center", icon: "alignCenter", key: "E" },
    { value: "right", label: "Align right", icon: "alignRight", key: "R" },
    { value: "justify", label: "Justify", icon: "alignJustify", key: "J" },
  ];
</script>

{#snippet signatureMenuView()}
  <SignatureMenu
    model={sigModel}
    current={signatureNow()}
    onpick={pickSignature}
    onmanage={() => {
      sigMenu = false;
      void bridge.openSettings("signatures");
    }}
    onclose={() => (sigMenu = false)}
  />
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section class="composer" class:dropping-files={droppingFiles} aria-label="New message" onkeydown={keydown} ondragover={filesDragged} ondragleave={() => (droppingFiles = false)} ondrop={filesDropped}>
  {#if heading}
    <p class="heading">
      <Icon name={heading.verb === "Forwarding" ? "forward" : "reply"} />
      <span class="verb">{heading.verb}</span>
      <span class="original" title={heading.subject}>{heading.subject}</span>
    </p>
  {/if}
  {#if error}<p role="alert" class="error">{error}</p>{/if}
  {#if attachQuestion}
    {@const held = attachQuestion}
    <div class="attach-question notice" role="alertdialog" aria-labelledby="{idPrefix}-attach-q" aria-describedby="{idPrefix}-attach-d">
      <Icon name="attach" />
      <span class="text">
        <strong id="{idPrefix}-attach-q">Did you mean to attach a file?</strong>
        <span id="{idPrefix}-attach-d">Your message mentions an attachment, but nothing is attached.</span>
      </span>
      <button
        class="primary"
        bind:this={attachQuestionAnchor}
        onclick={() => {
          attachQuestion = null;
          void attach();
        }}>Attach file</button
      >
      <button onclick={() => void send(held.sendAt, true)}>Send anyway</button>
      <button class="quiet" onclick={() => (attachQuestion = null)}>Cancel</button>
    </div>
  {/if}

  <div class="fields">
    <label for="{idPrefix}-from">From</label>
    {#if identities.length > 0}
      <select
        id="{idPrefix}-from"
        value={selectedKey}
        onchange={(e) => fromPicked(e.currentTarget.value)}
        disabled={moving}
      >
        {#if showGroups(from) || behalfChoices.length > 0}
          {#each from as group (group.accountId)}
            <optgroup label={groupLabel(group)}>
              {#each group.identities as identity (identity.id)}
                <option value="i:{identity.id}">{fromLabel(identity)}</option>
              {/each}
            </optgroup>
          {/each}
          {#if behalfChoices.length > 0}
            <optgroup label="On behalf of">
              {#each behalfChoices as b (b.choice.linkedAccountId)}
                <option value="b:{b.choice.linkedAccountId}">{fromLabel(b.choice.owner)}</option>
              {/each}
            </optgroup>
          {/if}
        {:else}
          {#each identities as identity (identity.id)}
            <option value="i:{identity.id}">{fromLabel(identity)}</option>
          {/each}
        {/if}
      </select>
      {#if onBehalfOf}
        <span aria-hidden="true"></span>
        <p class="behalf-note">{onBehalfNote(identities.find((i) => i.id === identityId), onBehalfOf)}</p>
      {/if}
      {#if from.find((g) => g.accountId === accountId)?.sendingOff}
        <span aria-hidden="true"></span>
        <p class="sending-off-note" role="note">
          Your organization turned off sending from mail apps for this account. Messages you send wait in the Outbox until your admin turns it on.
        </p>
      {/if}
    {:else}
      <span class="muted">No sending address yet; sync the account.</span>
    {/if}

    {#if outsiders.length > 0 && !externalDismissed}
      <div class="external-bar" role="status">
        <Icon name="globe" />
        <span class="external-text"
          ><b>{outsiders.length === 1 ? "1 recipient is" : `${outsiders.length} recipients are`} outside your organization:</b> {nameList(outsiders)}.</span
        >
        <button type="button" class="link" onclick={removeOutsiders}>Remove them</button>
        <button type="button" class="quiet close" aria-label="Dismiss" onclick={() => (externalDismissed = true)}><Icon name="close" /></button>
      </div>
    {/if}
    <button type="button" class="field-label" onclick={() => openPicker("to")} title="Select recipients ({IS_MAC ? "⇧⌘B" : "Ctrl+Shift+B"})">To</button>
    <div class="with-toggle">
      <RecipientField {bridge} {accountId} group={idPrefix} box="to" id="{idPrefix}-to" label="To" bind:value={to} onchange={changed} {...fieldProps} />
      {#if !showCopies}
        <button class="link" onclick={() => (showCopies = true)}>Cc/Bcc</button>
      {:else}
        <button
          class="link"
          disabled={cc.trim() !== "" || bcc.trim() !== ""}
          title={cc.trim() !== "" || bcc.trim() !== "" ? "Remove the Cc and Bcc recipients first" : undefined}
          onclick={() => (showCopies = false)}>Hide Cc/Bcc</button
        >
      {/if}
    </div>
    {#if showCopies}
      <button type="button" class="field-label" onclick={() => openPicker("cc")} title="Select recipients ({IS_MAC ? "⇧⌘B" : "Ctrl+Shift+B"})">Cc</button>
      <RecipientField {bridge} {accountId} group={idPrefix} box="cc" id="{idPrefix}-cc" label="Cc" bind:value={cc} onchange={changed} {...fieldProps} />
      <button type="button" class="field-label" onclick={() => openPicker("bcc")} title="Select recipients ({IS_MAC ? "⇧⌘B" : "Ctrl+Shift+B"})">Bcc</button>
      <RecipientField {bridge} {accountId} group={idPrefix} box="bcc" id="{idPrefix}-bcc" label="Bcc" bind:value={bcc} onchange={changed} {...fieldProps} />
    {/if}
    <label for="{idPrefix}-subject">Subject</label>
    <input id="{idPrefix}-subject" bind:value={subject} oninput={changed} spellcheck="true" lang={spellLanguage || undefined} />
  </div>

  <details class="options" bind:open={optionsOpen}>
    <summary
      >Options{#if !optionsOpen && importance !== "normal"}<span class="requested"
          >{importance === "high" ? "High" : "Low"} importance</span
        >{/if}{#if !optionsOpen && (receipts.read || (receipts.delivery && deliveryOffered))}<span class="requested"
          >Receipts requested</span
        >{/if}</summary
    >
    <div class="option">
      <label for="{idPrefix}-importance">Importance</label>
      <select
        id="{idPrefix}-importance"
        value={importance}
        onchange={(e) => {
          importance = e.currentTarget.value as Importance;
          changed();
        }}
      >
        <option value="high">High</option>
        <option value="normal">Normal</option>
        <option value="low">Low</option>
      </select>
    </div>
    <div class="option">
      <label
        ><input
          type="checkbox"
          checked={receipts.delivery && deliveryOffered}
          disabled={!deliveryOffered}
          onchange={(e) => {
            receipts.delivery = e.currentTarget.checked;
            changed();
          }}
        />Request a delivery receipt</label
      >
      {#if !deliveryOffered}<span class="reason">Your mail server does not offer delivery receipts.</span>{/if}
    </div>
    <div class="option">
      <label
        ><input
          type="checkbox"
          checked={receipts.read}
          onchange={(e) => {
            receipts.read = e.currentTarget.checked;
            changed();
          }}
        />Request a read receipt</label
      >
      <span class="reason">Recipients can choose not to send one.</span>
    </div>
  </details>

  <!-- Buttons keep the editor's focus and selection. One row; groups that do not fit move into More (card ux-94, D93). -->
  <div
    class="toolbar"
    role="toolbar"
    aria-label="Formatting"
    tabindex="-1"
    style={TOOLBAR_VARS}
    bind:this={toolbarElement}
    use:rovingToolbar
    onmousedown={(e) => {
      if (e.target instanceof HTMLElement && e.target.closest("button")) e.preventDefault();
    }}
  >
    <button title="Undo ({MOD}+Z)" aria-label="Undo" onclick={() => editor?.chain().focus().undo().run()} disabled={!canHistory("undo")}><Icon name="undo" /></button>
    <button title="Redo (Shift+{MOD}+Z)" aria-label="Redo" onclick={() => editor?.chain().focus().redo().run()} disabled={!canHistory("redo")}><Icon name="redo" /></button>
    {#if !folded.has("styles")}
      <span class="tool-sep" aria-hidden="true"></span>
      <select class="styles" aria-label="Styles" title="Styles" value={paragraphStyle()} onchange={(e) => setParagraphStyle(e.currentTarget.value as ParagraphStyle)}>
        {#each STYLES as s (s.id)}
          <option value={s.id}>{s.label}</option>
        {/each}
      </select>
      <select class="font" aria-label="Font" title="Font" value={fontSelectValue()} onchange={(e) => setStyle({ fontFamily: e.currentTarget.value === "" ? systemFontChoice() : e.currentTarget.value })}>
        {#each FONT_FAMILIES as font (font.label)}
          <option value={font.value ?? ""}>{font.label}</option>
        {/each}
      </select>
      <select class="size" aria-label="Font size" title="Font size" value={String(sizeValue(styleValue("fontSize"), defaultSize))} onchange={(e) => setStyle({ fontSize: sizeStyle(Number(e.currentTarget.value), defaultSize) })}>
        {#each sizeOptions(styleValue("fontSize"), defaultSize) as size (size)}
          <option value={String(size)}>{size}</option>
        {/each}
      </select>
    {/if}
    <span class="tool-sep" aria-hidden="true"></span>
    <button class:on={active("bold")} aria-pressed={active("bold")} title="Bold ({MOD}+B)" aria-label="Bold" onclick={() => editor?.chain().focus().toggleBold().run()}><b>B</b></button>
    <button class:on={active("italic")} aria-pressed={active("italic")} title="Italic ({MOD}+I)" aria-label="Italic" onclick={() => editor?.chain().focus().toggleItalic().run()}><i>I</i></button>
    <button class:on={active("underline")} aria-pressed={active("underline")} title="Underline ({MOD}+U)" aria-label="Underline" onclick={() => editor?.chain().focus().toggleUnderline().run()}><u>U</u></button>
    <ColourPicker label="Text colour" noneLabel="Automatic" colours={TEXT_COLOURS} value={styleValue("color")} onpick={(v) => setStyle({ color: v })} />
    <ColourPicker label="Highlight" noneLabel="No highlight" icon="highlight" colours={HIGHLIGHT_COLOURS} value={styleValue("backgroundColor")} onpick={(v) => setStyle({ backgroundColor: v })} />
    <span class="tool-sep" aria-hidden="true"></span>
    <button class:on={active("bulletList")} aria-pressed={active("bulletList")} title="Bulleted list" aria-label="Bulleted list" onclick={() => editor?.chain().focus().toggleBulletList().run()}><Icon name="bulletList" /></button>
    <button class:on={active("orderedList")} aria-pressed={active("orderedList")} title="Numbered list" aria-label="Numbered list" onclick={() => editor?.chain().focus().toggleOrderedList().run()}><Icon name="numberedList" /></button>
    <button class="wide" aria-haspopup="menu" title="Align" aria-label="Align" onclick={(e) => openMenu(e.currentTarget, "Align", alignItems())}
      ><Icon name={ALIGNMENTS.find((a) => a.value === currentAlignment())?.icon ?? "alignLeft"} /><Icon name="chevronDown" size={10} /></button
    >
    <span class="tool-sep" aria-hidden="true"></span>
    <button class:on={active("link")} aria-pressed={active("link")} title="Insert link ({MOD}+K)" aria-label="Insert link" onclick={openLinkDialog}><Icon name="link" /></button>
    <button title="Insert a picture" aria-label="Insert a picture" onclick={() => imageInput?.click()} disabled={busy || draft.sending}><Icon name="image" /></button>
    <input
      bind:this={imageInput}
      class="hidden"
      type="file"
      accept="image/png,image/jpeg,image/gif,image/webp"
      multiple
      tabindex="-1"
      aria-hidden="true"
      onchange={(e) => {
        const files = Array.from(e.currentTarget.files ?? []);
        e.currentTarget.value = "";
        void insertPictures(files);
      }}
    />
    {#if !folded.has("table")}
      <button title="Insert a table" aria-label="Insert a table" onclick={insertTable} disabled={inTable()}><Icon name="table" /></button>
      {#if inTable()}
        <button class="wide" aria-haspopup="menu" title="Table" aria-label="Table" onclick={(e) => openMenu(e.currentTarget, "Table", tableItems())}
          ><Icon name="table" /><Icon name="chevronDown" size={10} /></button
        >
      {/if}
    {/if}
    {#if !folded.has("insert")}
      <span class="tool-sep" aria-hidden="true"></span>
      <span class="menu-wrap">
        <button class:on={templateMenu === "template"} aria-haspopup="dialog" aria-expanded={templateMenu === "template"} title="Insert template" aria-label="Insert template" onclick={() => void openTemplateMenu("template")} disabled={busy || draft.sending}><Icon name="template" /></button>
        {#if templateMenu === "template"}
          <TemplateMenu items={templateItems} kind="template" onpick={insertTemplate} onclose={() => (templateMenu = null)} />
        {/if}
      </span>
      <span class="menu-wrap">
        <button class:on={templateMenu === "quick-text"} aria-haspopup="dialog" aria-expanded={templateMenu === "quick-text"} title="Quick text ({MOD}+J)" aria-label="Quick text" onclick={() => void openTemplateMenu("quick-text")} disabled={busy || draft.sending}><Icon name="quickText" /></button>
        {#if templateMenu === "quick-text"}
          <TemplateMenu items={templateItems} kind="quick-text" onpick={insertTemplate} onclose={() => (templateMenu = null)} />
        {/if}
      </span>
      <span class="menu-wrap">
        <button class="wide" class:on={sigMenu} aria-haspopup="menu" aria-expanded={sigMenu} title="Signature" aria-label="Signature" onclick={toggleSignatureMenu} disabled={busy || draft.sending}><Icon name="signature" /><Icon name="chevronDown" size={10} /></button>
        {#if sigMenu}
          {@render signatureMenuView()}
        {/if}
      </span>
    {/if}
    <span class="tool-fill" aria-hidden="true"></span>
    <span class="menu-wrap end">
      <button class:on={menu?.label === "More formatting"} aria-haspopup="menu" title="More formatting" aria-label="More formatting" onclick={(e) => openMenu(e.currentTarget, "More formatting", moreItems())}><Icon name="more" /></button>
      {#if templateMenu && folded.has("insert")}
        <TemplateMenu items={templateItems} kind={templateMenu} onpick={insertTemplate} onclose={() => (templateMenu = null)} />
      {/if}
      {#if sigMenu && folded.has("insert")}
        {@render signatureMenuView()}
      {/if}
    </span>
  </div>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="editor"
    class:dropping
    class:painting={painter !== null}
    style={defaultVars || undefined}
    bind:this={editorElement}
    onscroll={() => (scrollTick += 1)}
    onpastecapture={pasted}
    ondragover={dragged}
    ondragleave={() => (dropping = false)}
    ondrop={dropped}
  ></div>

  {#if selectedPicture() && !menu}
    {@const pic = selectedPicture()!}
    {@const at = pictureBarAt(pic.img)}
    <!-- The selected picture's commands (card ux-94); the buttons keep the editor's selection. -->
    <div
      class="picture-bar"
      role="toolbar"
      aria-label="Picture"
      tabindex="-1"
      style:left="{at.left}px"
      style:top="{at.top}px"
      onmousedown={(e) => e.preventDefault()}
    >
      <button class="quiet" aria-haspopup="menu" onclick={(e) => openMenu(e.currentTarget, "Size", sizeItems(pic))}><Icon name="resize" />Size<Icon name="chevronDown" size={10} /></button>
      <button class="quiet" onclick={() => (altDialog = { pos: pic.pos, alt: pic.alt })}><Icon name="altText" />Alt text…</button>
      <span class="bar-sep" aria-hidden="true"></span>
      <button class="quiet" onclick={() => editor?.chain().focus().deleteSelection().run()}><Icon name="trash" />Remove</button>
    </div>
  {/if}
  {#if pasteInfo}
    {@const at = pasteButtonAt()}
    {#if at}
      <button
        class="paste-options"
        class:on={menu?.label === "Paste options"}
        style:left="{at.left}px"
        style:top="{at.top}px"
        title="Paste options"
        aria-label="Paste options"
        aria-haspopup="menu"
        onmousedown={(e) => e.preventDefault()}
        onclick={(e) => openMenu(e.currentTarget, "Paste options", pasteItems())}><Icon name="paste" /><Icon name="chevronDown" size={10} /></button
      >
    {/if}
  {/if}
  {#if menu}
    <ContextMenu x={menu.x} y={menu.y} label={menu.label} items={menu.items} onclose={() => (menu = null)} />
  {/if}
  {#if linkDialog}
    <LinkDialog
      text={linkDialog.text}
      href={linkDialog.href}
      editing={linkDialog.editing}
      onsave={saveLink}
      onremove={removeLink}
      oncancel={() => {
        linkDialog = null;
        editor?.commands.focus();
      }}
    />
  {/if}
  {#if altDialog}
    {@const target = altDialog}
    <AltTextDialog
      alt={target.alt}
      onsave={(alt) => {
        // Read before closing: `target` follows the dialog's state.
        const pos = target.pos;
        altDialog = null;
        setPictureAttrs(pos, { alt });
      }}
      oncancel={() => {
        altDialog = null;
        editor?.commands.focus();
      }}
    />
  {/if}

  {#if draft.quote && !quoteMoved}
    <!-- A complex original (card ux-91, D89): its body keeps its layout in
         this frame, sanitized in the core and sent as it is (invariant 7). -->
    <section class="original" aria-label="Original message">
      <p class="original-head">
        <Icon name="lock" size={12} />
        <span>{FRAME_NOTE}</span>
        <button class="quiet" onclick={() => (askEditOriginal = true)} disabled={busy || draft.sending || draft.quoteEditable == null}
          ><Icon name="edit" />Edit original</button
        >
      </p>
      <iframe class="quote" title="Original message" sandbox="" referrerpolicy="no-referrer" srcdoc={withZoom(draft.quote, quoteZoom)}></iframe>
    </section>
  {/if}
  {#if askEditOriginal}
    <AskDialog
      title={EDIT_ORIGINAL.title}
      text={EDIT_ORIGINAL.text}
      action={EDIT_ORIGINAL.action}
      focusCancel
      onconfirm={() => void editOriginal()}
      oncancel={() => (askEditOriginal = false)}
    />
  {/if}

  {#if askDiscard}
    <AskDialog title={DISCARD.title} text={DISCARD.text} action={DISCARD.action} danger onconfirm={() => void discardNow()} oncancel={() => (askDiscard = false)} />
  {/if}

  <ComposerAttachments {bridge} {draftId} {attachments} bind:pending {thumbs} {busy} onremove={(id) => void detach(id)} onshow={(file) => void showInMessage(file)} />

  <div class="actions">
    <span class="split">
      <button class="primary" onclick={() => void send()} disabled={busy}><Icon name="send" />Send <kbd>{IS_MAC ? "⌘↵" : "Ctrl+↵"}</kbd></button>
      <button
        class="primary caret"
        aria-label="More ways to send"
        aria-haspopup="menu"
        aria-expanded={sendMenu}
        onclick={() => (sendMenu = !sendMenu)}
        onkeydown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            sendMenu = false;
          }
        }}
        disabled={busy}
      ><Icon name="chevronDown" /></button>
      {#if sendMenu}
        <ul class="send-menu" role="menu" aria-label="Send">
          <li role="none">
            <button role="menuitem" onclick={() => { sendMenu = false; sendLater = true; }} onkeydown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            sendMenu = false;
          }
        }}><Icon name="clock" />Send later…</button>
          </li>
        </ul>
      {/if}
    </span>
    <button onclick={attach} disabled={busy || draft.sending} title="Attach files"><Icon name="attach" />Attach</button>
    <button class="quiet" onclick={() => { saveAsError = null; savingAsTemplate = true; }} disabled={busy || draft.sending} title="Keep this message as a template"><Icon name="template" />Save as template</button>
    <button class="quiet danger" onclick={discard} disabled={busy}><Icon name="trash" />Discard</button>
    {#if onpopout}
      <button class="quiet" onclick={() => void popOut()} disabled={busy} title="Open in a window of its own"><Icon name="popout" />Pop out</button>
    {/if}
    {#if !windowed}
      <button class="quiet" onclick={close} disabled={busy}>Close</button>
    {/if}
    {#if status}<span class="muted status">{status}</span>{/if}
  </div>
</section>

{#if nameCheck && nameCheck.questions[nameCheck.step]}
  {@const q = nameCheck.questions[nameCheck.step]!}
  {#key nameCheck.step}
    <CheckNamesDialog
      text={q.text}
      options={q.options}
      step={nameCheck.step + 1}
      total={nameCheck.questions.length}
      sending={nameCheck.sending !== null}
      onchoose={(c) => void nameChosen(c)}
      oncancel={() => (nameCheck = null)}
    />
  {/key}
{/if}

{#if picker}
  <AddressPicker {bridge} {accountId} initialBox={picker.box} onapply={applyPicker} oncancel={closePicker} />
{/if}


{#if savingAsTemplate}
  <SaveAsTemplate
    initial={subject.trim()}
    error={saveAsError}
    busy={saveAsBusy}
    onsave={(name) => void saveAsTemplate(name)}
    oncancel={() => (savingAsTemplate = false)}
  />
{/if}

{#if sendLater}
  <SendLater limit={holdLimit} onschedule={(at) => void send(at)} oncancel={() => (sendLater = false)} />
{/if}

<style>
  .split {
    position: relative;
    display: inline-flex;
  }
  .split > .primary:first-child {
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }
  .split > .caret {
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
    border-left: 1px solid color-mix(in srgb, currentColor 35%, transparent);
    padding: 0 var(--space-2);
    min-width: 0;
  }
  .menu-wrap {
    position: relative;
    display: inline-flex;
  }
  .send-menu {
    position: absolute;
    bottom: 100%;
    left: 0;
    z-index: 5;
    margin: 0 0 var(--space-2);
    padding: 4px;
    list-style: none;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    min-width: 10rem;
  }
  .send-menu button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    justify-content: flex-start;
    background: transparent;
    border: 0;
    white-space: nowrap;
  }
  .composer {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    overflow: auto;
    background: var(--surface);
  }
  .actions {
    position: sticky;
    bottom: 0;
    display: flex;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-3) var(--space-5);
    border-top: 1px solid var(--line);
    background: var(--surface);
  }
  .actions .status {
    margin-left: auto;
  }
  .actions kbd {
    margin-left: var(--space-2);
    padding: 0 var(--space-2);
    border: 1px solid color-mix(in srgb, currentColor 40%, transparent);
    border-radius: var(--radius-sm);
    font: inherit;
    font-size: var(--text-sm);
    color: inherit;
    opacity: 0.85;
  }
  .actions .danger {
    color: var(--danger);
  }
  .sending-off-note {
    margin: 0;
    color: var(--sun-text);
    font-size: var(--text-sm);
  }
  .behalf-note {
    display: flex;
    align-items: center;
    margin: 0;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  /* Header fields read as lines of a letter, not as a form. */
  .fields {
    display: grid;
    grid-template-columns: 4.5rem 1fr;
    align-items: center;
    padding: 0 var(--space-5);
    border-bottom: 1px solid var(--line);
  }
  .fields > * {
    min-height: 36px;
    border-bottom: 1px solid var(--line);
  }
  .fields > :nth-last-child(-n + 2) {
    border-bottom: 0;
  }
  .fields label {
    display: flex;
    align-items: center;
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  .fields .field-label {
    justify-self: start;
    min-height: 0;
    padding: 2px var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: none;
    color: var(--text-tertiary);
    font-size: var(--text-md);
  }
  .fields .field-label:hover {
    background: var(--surface-sunken);
    color: var(--text);
  }
  .fields input,
  .fields select {
    width: 100%;
    border: 0;
    border-radius: 0;
    background-color: transparent;
    font-size: var(--text-base);
  }
  /* The rule under From runs under the field as well as its label. */
  .fields select {
    border-bottom: 1px solid var(--line);
  }
  .fields input:focus-visible,
  .fields select:focus-visible {
    outline: 0;
    box-shadow: inset 0 -2px 0 var(--accent);
  }
  .fields > span {
    display: flex;
    align-items: center;
  }
  #compose-subject {
    font-weight: var(--weight-medium);
  }
  /* The Options disclosure (card p4-14). */
  .options {
    padding: 0 var(--space-5);
    border-bottom: 1px solid var(--line);
    font-size: var(--text-md);
  }
  .options summary {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: 32px;
    color: var(--text-tertiary);
    cursor: default;
  }
  .requested {
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }
  .option {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--space-3);
    padding-bottom: var(--space-3);
  }
  .option label {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .reason {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }
  .external-bar {
    grid-column: 1 / -1;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-4);
    background: var(--sun-soft);
    border: 1px solid var(--sun-line);
    border-radius: var(--radius-md);
    color: var(--sun-text);
    font-size: var(--text-md);
  }
  .external-bar > :global(svg) {
    flex-shrink: 0;
    width: 16px;
    height: 16px;
  }
  .external-text {
    flex: 1;
    min-width: 0;
  }
  .external-bar .close {
    min-height: 0;
    width: 24px;
    height: 24px;
    padding: 4px;
  }
  .with-toggle {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .fields > :global(.field) {
    border-bottom: 1px solid var(--line);
  }
  .with-toggle > :global(.field) {
    flex: 1;
    min-width: 0;
  }
  /* One row that never wraps or scrolls (card ux-94, D93): every part has a
     fixed width from `toolbarFit.ts` (the --tb-* properties), and groups that
     do not fit move into More. */
  .toolbar {
    display: flex;
    align-items: center;
    gap: var(--tb-gap);
    padding: var(--space-2) var(--tb-pad);
    border-bottom: 1px solid var(--line);
    background: var(--surface-sunken);
    flex-wrap: nowrap;
    min-width: 0;
    /* Its row of fixed widths must not widen the composer; what does not fit goes into More. */
    contain: inline-size;
  }
  .toolbar button {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--tb-btn);
    min-height: 28px;
    min-width: 0;
    padding: 0;
    border-color: transparent;
    background: transparent;
    box-shadow: none;
    color: var(--text-secondary);
  }
  .toolbar button:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }
  .toolbar button.on {
    background: var(--surface-selected);
    color: var(--text);
  }
  .toolbar button:active:not(:disabled) {
    background: var(--surface-pressed);
  }
  .toolbar button.wide {
    width: var(--tb-wide);
    gap: 1px;
  }
  .toolbar :global(.colour-wrap > button) {
    position: relative;
    width: var(--tb-btn);
    padding: 0;
    gap: 0;
    justify-content: center;
  }
  /* Highlight shows its colour as a bar under the marker, as in the screens. */
  .toolbar :global(.colour-wrap .swatch.current.under) {
    position: absolute;
    left: 6px;
    bottom: 3px;
    width: 14px;
    height: 3px;
    border: 0;
    border-radius: 1px;
  }
  .tool-sep {
    flex: none;
    width: 1px;
    height: 16px;
    margin: 0 calc((var(--tb-sep) - 1px) / 2);
    background: var(--line-strong);
  }
  .tool-fill {
    flex: 1 1 0;
    min-width: 0;
  }
  .menu-wrap.end :global(.template-menu) {
    left: auto;
    right: 0;
  }
  .editor.painting :global(.ProseMirror) {
    cursor: copy;
  }
  /* The selected picture (card ux-94): outline, eight handles and the size label. */
  .editor :global(.nm-picture) {
    position: relative;
    display: inline-block;
    line-height: 0;
    max-width: 100%;
  }
  .editor :global(.nm-picture.selected img) {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .editor :global(.nm-picture-handle),
  .editor :global(.nm-picture-size) {
    display: none;
    position: absolute;
  }
  .editor :global(.nm-picture.selected .nm-picture-handle) {
    display: block;
    width: 9px;
    height: 9px;
    box-sizing: border-box;
    background: var(--surface);
    border: 1.5px solid var(--accent);
    border-radius: 2px;
    touch-action: none;
  }
  .editor :global(.nm-picture.selected .nm-picture-size) {
    display: block;
    right: 6px;
    bottom: 6px;
    padding: 2px 6px;
    border-radius: 4px;
    background: var(--text);
    color: var(--canvas);
    font: var(--weight-strong) 11px/1.4 var(--font-ui);
    pointer-events: none;
  }
  .editor :global(.nm-picture-handle[data-handle="nw"]) { left: -5px; top: -5px; cursor: nwse-resize; }
  .editor :global(.nm-picture-handle[data-handle="n"]) { left: calc(50% - 5px); top: -5px; cursor: ns-resize; }
  .editor :global(.nm-picture-handle[data-handle="ne"]) { right: -5px; top: -5px; cursor: nesw-resize; }
  .editor :global(.nm-picture-handle[data-handle="w"]) { left: -5px; top: calc(50% - 5px); cursor: ew-resize; }
  .editor :global(.nm-picture-handle[data-handle="e"]) { right: -5px; top: calc(50% - 5px); cursor: ew-resize; }
  .editor :global(.nm-picture-handle[data-handle="sw"]) { left: -5px; bottom: -5px; cursor: nesw-resize; }
  .editor :global(.nm-picture-handle[data-handle="s"]) { left: calc(50% - 5px); bottom: -5px; cursor: ns-resize; }
  .editor :global(.nm-picture-handle[data-handle="se"]) { right: -5px; bottom: -5px; cursor: nwse-resize; }
  .picture-bar {
    position: fixed;
    z-index: 12;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 3px;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-2);
    font-size: var(--text-sm);
  }
  .picture-bar button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-height: 26px;
    padding: 0 var(--space-3);
  }
  .bar-sep {
    width: 1px;
    align-self: stretch;
    margin: 4px 2px;
    background: var(--line);
  }
  .paste-options {
    position: fixed;
    z-index: 11;
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 24px;
    min-height: 24px;
    padding: 0 5px 0 6px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    background: var(--surface-raised);
    box-shadow: var(--shadow-1);
    color: var(--text-secondary);
  }
  .paste-options.on {
    border-color: var(--accent);
  }
  .hidden {
    display: none;
  }
  .composer.dropping-files {
    outline: 2px dashed var(--accent);
    outline-offset: -4px;
  }
  .editor.dropping {
    outline: 2px dashed var(--accent);
    outline-offset: -4px;
  }
  .editor {
    flex: 1 0 10rem;
    padding: var(--space-4) var(--space-5);
    cursor: text;
    /* Text zoom (card p4-22) scales the text, not the box; CSS zoom on an editable area misplaces the caret in some engines. */
    font-size: calc(var(--text-base) * var(--text-zoom, 1));
    line-height: 1.55;
    /* The default font of Settings, Compose (card ux-93); unset, the editor looks as it always did. */
    font-family: var(--compose-font, inherit);
    color: var(--compose-colour, inherit);
  }
  .editor[style*="--compose-size"] {
    font-size: calc(var(--compose-size) * var(--text-zoom, 1));
  }
  /* The original of a reply or forward, from its rule down, keeps its own look (card ux-91). */
  .editor :global(.ProseMirror > hr),
  .editor :global(.ProseMirror > hr ~ *) {
    font-family: var(--font-ui);
    font-size: calc(var(--text-base) * var(--text-zoom, 1));
    color: var(--text);
  }
  .attach-question {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    margin: var(--space-3) var(--space-5) 0;
  }
  .attach-question .text {
    flex: 1 1 16rem;
  }
  /* ProseMirror's own required styles (TipTap's injected CSS is off). */
  .editor :global(.ProseMirror) {
    min-height: 9rem;
    outline: none;
    white-space: pre-wrap;
    word-wrap: break-word;
  }
  .editor :global(.ProseMirror p) {
    margin: 0 0 0.6em;
  }
  .editor :global(.ProseMirror img) {
    max-width: 100%;
    height: auto;
  }
  .editor :global(.ProseMirror img.ProseMirror-selectednode),
  .editor :global(.ProseMirror .nm-picture.ProseMirror-selectednode) {
    outline: none;
  }
  .editor :global(.ProseMirror table) {
    border-collapse: collapse;
    margin: 0 0 0.6em;
  }
  .editor :global(.ProseMirror th),
  .editor :global(.ProseMirror td) {
    border: 1px solid var(--line-strong);
    padding: var(--space-2) var(--space-3);
    min-width: 3rem;
    vertical-align: top;
  }
  .editor :global(.ProseMirror th) {
    background: var(--surface-sunken);
    text-align: left;
  }
  .editor :global(.ProseMirror th p),
  .editor :global(.ProseMirror td p) {
    margin: 0;
  }
  .editor :global(.ProseMirror .selectedCell) {
    background: var(--accent-soft);
  }
  .toolbar select {
    flex: none;
    min-height: 28px;
    min-width: 0;
    font: inherit;
    font-size: var(--text-sm);
  }
  .toolbar .styles {
    width: var(--tb-styles);
  }
  .toolbar .font {
    width: var(--tb-font);
  }
  .toolbar .size {
    width: var(--tb-size);
  }
  .editor :global(.ProseMirror-hideselection *::selection) {
    background: transparent;
  }
  .heading {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: 0;
    padding: var(--space-4) var(--space-5) var(--space-2);
    color: var(--text-secondary);
    font-size: var(--text-md);
    min-width: 0;
  }
  .heading .original {
    color: var(--text);
    font-weight: var(--weight-strong);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The original in the body (card ux-91): the rule above its header block. */
  .editor :global(.ProseMirror hr) {
    border: 0;
    border-top: 1px solid var(--line-strong);
    margin: 14px 0 8px;
  }
  .editor :global(.ProseMirror hr.ProseMirror-selectednode) {
    outline: 2px solid var(--accent);
  }
  .original {
    flex: 0 0 16rem;
    display: flex;
    flex-direction: column;
    min-height: 0;
    margin: 0 var(--space-5) var(--space-5);
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .original-head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: 0;
    padding: 7px 8px 7px 12px;
    background: var(--surface-sunken);
    border-bottom: 1px solid var(--line);
    font-size: var(--text-sm);
    color: var(--text-secondary);
  }
  .original-head button {
    margin-left: auto;
    flex: none;
  }
  .quote {
    flex: 1;
    min-height: 0;
    width: 100%;
    border: 0;
    background: #ffffff;
  }
  .muted {
    font-size: var(--text-sm);
  }
  .error {
    margin: 0;
    padding: var(--space-3) var(--space-5);
  }
</style>
