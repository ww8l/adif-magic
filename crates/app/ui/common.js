// What both pages use: calling Rust, dialogs, and editing text from the menu.

const { invoke } = window.__TAURI__.core;
const here = window.__TAURI__.webviewWindow.getCurrentWebviewWindow();

export { invoke };
export const listen = (name, act) => here.listen(name, (event) => act(event.payload));
export const $ = (id) => document.getElementById(id);

/** Builds an element. Text only ever goes in as text: a log can hold anything. */
export function make(tag, properties = {}, ...children) {
  const element = Object.assign(document.createElement(tag), properties);
  element.append(...children);
  return element;
}

// Dialogs

export const modalOpen = () => document.querySelector("dialog[open]") !== null;

/**
 * Shows a dialog and waits for a button. Buttons are [value, label], the default last;
 * Escape gives null, the same as a button whose value is null.
 */
export function ask({ title, text = "", body = null, buttons = [[true, "OK"]], onShow = null }) {
  return new Promise((resolve) => {
    const before = document.activeElement;
    const dialog = make("dialog");
    const finish = (value) => {
      if (!dialog.isConnected) return;
      dialog.close();
      dialog.remove();
      before?.focus?.({ preventScroll: true });
      resolve(value);
    };
    const row = make("div", { className: "buttons" });
    buttons.forEach(([value, label], index) => {
      const last = index === buttons.length - 1;
      const button = make("button", { type: last ? "submit" : "button", textContent: label });
      if (last) button.className = "primary";
      else button.addEventListener("click", () => finish(value));
      row.append(button);
    });
    const form = make("form", {}, make("h2", { textContent: title }));
    if (text) form.append(make("p", { textContent: text }));
    if (body) form.append(body);
    if (buttons.length) form.append(row);
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      finish(buttons.at(-1)?.[0] ?? null);
    });
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      if (buttons.length) finish(null);
    });
    dialog.append(form);
    document.body.append(dialog);
    dialog.showModal();
    (dialog.querySelector("input[type=text]") ?? row.lastChild)?.focus();
    onShow?.(finish, dialog);
  });
}

/** Rust's problems have a title and a detail. Anything else is a fault in the page. */
export function showProblem(problem) {
  const known = problem && typeof problem.title === "string";
  return ask({
    title: known ? problem.title : "Something went wrong.",
    text: known ? problem.detail : String(problem?.message ?? problem),
  });
}

/** A scrolling list of ticks. Returns the element and a way to read what is ticked. */
export function ticks(labels, isOn = () => true) {
  const boxes = labels.map((_, index) =>
    make("input", { type: "checkbox", checked: isOn(index) }));
  const list = make("div", { className: "list" });
  labels.forEach((label, index) => list.append(make("label", {}, boxes[index], ` ${label}`)));
  return { list, ticked: () => boxes.flatMap((box, index) => (box.checked ? [index] : [])) };
}

// Text being typed

export function textField() {
  const at = document.activeElement;
  return at?.matches?.("textarea, input[type=text], input[type=password]") ? at : null;
}

/** An editing item from the menu, meant for the text field that has the keyboard. */
export async function editText(id) {
  const field = textField();
  if (!field) return;
  const selected = field.value.slice(field.selectionStart, field.selectionEnd);
  const secret = field.type === "password";
  if (id === "select-all") field.select();
  else if (id === "undo" || id === "redo") stepText(field, id);
  else if (id === "delete") document.execCommand("delete");
  else if ((id === "copy" || id === "cut") && selected && !secret) {
    await invoke("clipboard_write", { text: selected });
    if (id === "cut" && textField() === field) document.execCommand("delete");
  } else if (id === "paste") {
    // Without the line break that so often comes along at the end, which would be an
    // unseen part of a password. Only a cell can hold the ones in between.
    const copied = (await invoke("clipboard_read")).replace(/^[\r\n]+|[\r\n]+$/g, "");
    const text = field.matches("textarea")
      ? copied.replace(/\r\n?/g, "\n") : copied.replace(/\s*[\r\n]+\s*/g, " ");
    if (text && textField() === field) document.execCommand("insertText", false, text);
  }
}

// Undo inside a text field. The web view has its own, but keeps one list for the whole
// page: undoing in a cell could undo old typing in the find bar instead, and take the
// keyboard there. Here each field has a list, which ends when the field does.

const histories = new WeakMap();

/** A field's history, begun again if something other than typing changed the value. */
function historyOf(field) {
  let history = histories.get(field);
  if (history?.now !== field.value) {
    history = { now: field.value, past: [], future: [], kind: null, when: 0 };
    histories.set(field, history);
  }
  return history;
}

document.addEventListener("focusin", () => { if (textField()) historyOf(textField()); });
document.addEventListener("input", ({ target, inputType, data, isComposing, timeStamp }) => {
  const history = histories.get(target);
  if (!history || history.now === target.value) return;
  // A run of typing, or of deleting, is one step. A paste is a step of its own.
  const small = isComposing || (data?.length ?? 1) <= 1;
  const kind = small && /^(insert(Composition)?Text|delete)/.test(inputType) ? inputType : null;
  const same = kind && kind === history.kind && (isComposing || timeStamp - history.when < 1000);
  if (!same) history.past.push(history.now);
  Object.assign(history, { now: target.value, future: [], kind, when: timeStamp });
}, true);

function stepText(field, id) {
  const history = historyOf(field);
  const [from, to] = id === "undo" ? [history.past, history.future] : [history.future, history.past];
  if (!from.length) return;
  const was = history.now;
  to.push(was);
  history.now = field.value = from.pop();
  history.kind = null;
  // The caret goes to the end of what changed.
  let tail = 0;
  const most = Math.min(was.length, field.value.length);
  while (tail < most && was.at(-1 - tail) === field.value.at(-1 - tail)) tail += 1;
  field.setSelectionRange(field.value.length - tail, field.value.length - tail);
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

// From the clock, so that a page opened again under the same name goes on counting up.
let turn = Date.now();
/** Tells the menu bar what can be done now. Numbered, because these can overtake. */
export function tellMenu(selection = false) {
  turn += 1;
  const context = { turn, text: textField() !== null, selection, modal: modalOpen() };
  return invoke("context", { context });
}

// Shortcuts on Windows and Linux, where the page gets the keys and the menu does not.
// On the Mac the menu has them, and handling them here as well would do everything twice.

const KEYS = {
  "o": "open", "w": "close", "s": "save", "shift+s": "save-as", "z": "undo",
  "shift+z": "redo", "y": "redo", "x": "cut", "c": "copy", "v": "paste", "a": "select-all",
  "backspace": "delete", "f": "find", "alt+f": "find-replace", "h": "find-replace",
  "g": "find-next", "shift+g": "find-previous", "d": "duplicates", "l": "qrz", "p": "pota",
  ",": "settings", "q": "quit",
};

export function shortcutFor(event) {
  if (!event.ctrlKey || event.metaKey) return null;
  const keys = `${event.altKey ? "alt+" : ""}${event.shiftKey ? "shift+" : ""}`;
  return KEYS[keys + letter(event)] ?? null;
}

/**
 * The key's letter, or the one printed there on a Latin keyboard when the layout in use
 * has its own alphabet. A layout that only moves the Latin letters is taken at its word.
 */
function letter({ key, code }) {
  const own = key.length === 1 && key.charCodeAt(0) > 127;
  return (own && code.match(/^Key([A-Z])$/)?.[1] || key).toLowerCase();
}

const RUST_DOES = new Set(["open", "close", "settings", "quit"]);

/** `act` gets the page's own items directly, which keeps quick ones in order. */
export function useShortcuts(act) {
  document.addEventListener("keydown", (event) => {
    const id = shortcutFor(event);
    if (!id) return;
    event.preventDefault();
    if (RUST_DOES.has(id)) invoke("menu_action", { id });
    else act(id);
  });
}

/** The browser's own menu is for text. Elsewhere it offers things like Reload. */
document.addEventListener("contextmenu", (event) => {
  if (!event.target.matches("textarea, input[type=text], input[type=password]")) {
    event.preventDefault();
  }
});
