/**
 * What the package asks the app for. The editor imports nothing from the app
 * (D94), so the pieces of the app's look that the toolbar draws, its icons,
 * colour popover and roving tab stop, come in as values of these types.
 */

import type { Component } from "svelte";
import type { Action } from "svelte/action";

/** Draws the icon `name` of the app's icon set. */
export type IconComponent = Component<{ name: string; size?: number }>;

/** The colour popover of the toolbar: a button that opens swatches. */
export type ColourPickerComponent = Component<{
  label: string;
  noneLabel: string;
  colours: ReadonlyArray<{ name: string; value: string }>;
  /** The highlighter icon; without it the button draws the letter A. */
  icon?: "highlight";
  /** The colour of the bar under the icon until the user picks one (card ux-125). */
  initial: string;
  disabled?: boolean;
  onpick: (value: string | null) => void;
}>;

/** One entry of a menu the toolbar asks the app to show; the same shape as the app's context menu. */
export interface EditorMenuItem {
  label: string;
  /** Shortcut text shown at the right. */
  hint?: string;
  disabled?: boolean;
  checked?: boolean;
  /** With `checked`: one of a set of which one is chosen. */
  radio?: boolean;
  /** The name of an icon of the app's set. */
  icon?: string;
  /** A line above the item. */
  separator?: boolean;
  danger?: boolean;
  submenu?: EditorMenuItem[];
  /** A fixed class name that shows the label in a paragraph style's look. */
  preview?: string;
  /** A colour (`#rrggbb`) shown as a swatch: a submenu of swatches is drawn as a palette (card ux-97). */
  swatch?: string;
  onselect: () => void;
}

/** The app's look and platform, for the toolbar. */
export interface ToolbarHost {
  Icon: IconComponent;
  ColourPicker: ColourPickerComponent;
  /** Svelte action that makes the buttons of a toolbar one tab stop. */
  roving: Action<HTMLElement>;
  /** True on macOS: tooltips say Cmd, menu hints use the Mac's symbols. */
  mac: boolean;
  /** A shortcut as text for a tooltip or menu: `hint("k")`, `hint("x", { shift: true })`; the Mod key is implied. */
  hint: (key: string, extra?: { shift?: boolean; ctrl?: boolean }) => string;
  /** Opens a menu below `anchor`; the app draws it. */
  openMenu: (anchor: HTMLElement, label: string, items: EditorMenuItem[]) => void;
  /** Closes the menu opened with `openMenu`. */
  closeMenu: () => void;
  /** The label of the open menu, or null. */
  openMenuLabel: () => string | null;
}
