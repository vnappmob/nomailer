/** Where the composer inserts a signature: new messages only, or also replies and forwards. */
export type SignaturePlacement = "new" | "all";

const PLACEMENT_KEY = "signaturePlacement";

/** Reads the preference; a per-installation convenience, so a failure gives the default. */
export function loadPlacement(): SignaturePlacement {
  try {
    return localStorage.getItem(PLACEMENT_KEY) === "new" ? "new" : "all";
  } catch {
    return "all";
  }
}

export function savePlacement(placement: SignaturePlacement) {
  try {
    localStorage.setItem(PLACEMENT_KEY, placement);
  } catch {
    // The choice then lasts until the app closes.
  }
}
