// Whether the keyboard stays inside something drawn over the window.
//
// Walks Tab and Shift+Tab from wherever the focus is and says, after each
// press, whether the focus is inside `selector`. A dialog over the window
// keeps the keyboard: what is behind it is not to be reached, or changed,
// while it is open.
export async function walkKeyboard(page, selector, keys = ["Tab", "Tab", "Tab", "Tab", "Tab", "Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab"]) {
  const where = () => page.evaluate((sel) => {
    const box = document.querySelector(sel);
    const at = document.activeElement;
    if (!box) return "no dialog";
    if (at && box.contains(at)) return "inside";
    return `outside:${at?.getAttribute?.("data-field") ?? at?.getAttribute?.("data-action") ?? at?.className ?? at?.tagName ?? "nothing"}`.slice(0, 60);
  }, selector);
  const walked = [];
  for (const key of keys) {
    await page.keyboard.press(key);
    walked.push(await where());
  }
  return walked;
}

/** True when every step of a walk stayed inside. */
export const stayedInside = (walked) => walked.length > 0 && walked.every((w) => w === "inside");
