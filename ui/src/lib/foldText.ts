/**
 * Lower case without diacritics, for matching as the search index does: `đ`
 * counts as `d`, which decomposing does not do (card perf-12, D111).
 */
export function foldText(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/đ/g, "d");
}
