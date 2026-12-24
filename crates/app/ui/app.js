// One window: the welcome screen, or a log and the commands that act on it.

import * as grid from "./grid.js";
import { duplicates, pota, qrz } from "./commands.js";
import {
  $, ask, editText, invoke, listen, make, modalOpen, showProblem, tellMenu as sayWhatIsPossible,
  textField, useShortcuts,
} from "./common.js";

let view = null;
let menuColumn = null;
let toastTimer = 0;

function toast(text) {
  $("toast").textContent = text;
  $("toast").hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { $("toast").hidden = true; }, 2500);
}

// Commands run one at a time, each after any edit in progress has been finished. A row
// number is only good for the log it was read from, and this is what keeps them in step.

let last = Promise.resolve();

/** `failed` is for whoever is waiting to hear how it went. */
function inTurn(act, failed) {
  last = last.then(async () => {
    try {
      await grid.commitEdit();
      await act?.();
    } catch (problem) {
      failed?.();
      await showProblem(problem);
    }
    tellMenu();
  });
  return last;
}

// Showing

function changed(next) {
  view = next;
  $("count").textContent = `${view.rows.toLocaleString()} ${view.rows === 1 ? "QSO" : "QSOs"}`;
  $("banner").hidden = !view.warning;
  $("warning").textContent = $("warning").title = view.warning ?? "";
  tellMenu();
}

async function show(next, options) {
  await grid.show(next, options);
  changed(next);
}

async function load() {
  const screen = await invoke("screen");
  $("welcome").hidden = screen.log !== null;
  $("log").hidden = screen.log === null;
  if (screen.log) {
    grid.reset();
    await show(screen.log);
    grid.focusGrid();
  } else {
    $("recent").hidden = screen.recent.length === 0;
    $("recent").querySelector("ul").replaceChildren(...screen.recent.map((name, index) => {
      const button = make("button", { textContent: name });
      button.addEventListener("click", () => invoke("open_recent", { index }));
      return make("li", {}, button);
    }));
  }
  return screen;
}

/** Undo in the find bar means the log: a replace is done from there. */
const inFindBar = () => $("findbar").contains(document.activeElement);

const tellMenu = () => sayWhatIsPossible(grid.selection.size > 0);

// Editing

const rows = () => [...grid.selection].sort((a, b) => a - b);

async function step(command) {
  const { view: next, row } = await invoke(command);
  await show(next, { row, keepSelection: row !== null });
  if (row !== null) grid.select([row]);
}

async function remove() {
  if (!grid.selection.size) return;
  const next = await invoke("delete_rows", { rows: rows(), revision: view.revision });
  await show(next, { keepSelection: false });
}

async function copy() {
  if (grid.selection.size) await invoke("copy_rows", { rows: rows(), revision: view.revision });
}

/** Below the selection, or at the end when there is none. */
async function paste() {
  const at = grid.selection.size ? rows().at(-1) + 1 : view.rows;
  const pasted = await invoke("paste_rows", { at });
  if (!pasted.count) return toast("The clipboard holds no QSOs.");
  await show(pasted.view, { keepSelection: false });
  grid.select(Array.from({ length: pasted.count }, (_, index) => pasted.start + index));
}

// Find

function status(text, none = false) {
  $("found").textContent = text;
  $("found").classList.toggle("none", none);
}

function findButtons(total) {
  for (const id of ["replace", "replace-all", "previous", "next"]) $(id).disabled = !total;
}

async function find(step) {
  const text = $("find").value;
  if (!text) {
    findButtons(0);
    return status("");
  }
  const hit = await invoke("find", { text, from: grid.leadRow(), step });
  // Another letter was typed while this was looking.
  if ($("find").value !== text) return;
  findButtons(hit.total);
  if (hit.row === null) return status("Not found", true);
  grid.select([hit.row]);
  status(`${hit.ordinal} of ${hit.total}`);
}

function openFind(field) {
  $("findbar").hidden = false;
  $(field).focus();
  $(field).select();
}

function closeFind() {
  $("findbar").hidden = true;
  grid.focusGrid();
}

async function replace(all) {
  const text = $("find").value;
  if (!text) return;
  const { view: next, count } = await invoke("replace", {
    text, replacement: $("replacement").value, rows: all ? null : rows(),
  });
  if (count) await show(next);
  if (!all) return find("next");
  const left = await invoke("find", { text, from: null, step: "next" });
  findButtons(left.total);
  status(count === 1 ? "Replaced in 1 QSO" : `Replaced in ${count} QSOs`);
}

// Files

/** True once the log is on disk. */
async function save() {
  let saved = await invoke("save", { anyway: false });
  if (saved.outcome === "changed-on-disk") {
    const answer = await ask({
      title: `${view.name} has been changed, moved or deleted by something else.`,
      text: "Saving will put this window's version there and lose the other one.",
      buttons: [["as", "Save As…"], [null, "Cancel"], ["save", "Save Anyway"]],
    });
    if (answer === "as") return saveAs();
    if (answer !== "save") return false;
    saved = await invoke("save", { anyway: true });
  }
  changed(saved.view);
  return saved.outcome === "saved";
}

async function saveAs() {
  const saved = await invoke("save_as");
  changed(saved.view);
  return saved.outcome === "saved";
}

async function revert() {
  if (view.dirty) {
    const sure = await ask({
      title: `Go back to ${view.name} as it is on disk?`,
      text: "Every change since the last save is lost, and this cannot be undone.",
      buttons: [[null, "Cancel"], [true, "Revert"]],
    });
    if (!sure) return;
  }
  await show(await invoke("revert"), { keepSelection: false });
}

/** Whether this window may go: nothing unsaved, or the operator has said what to do. */
async function mayClose() {
  if (!view?.dirty) return true;
  const answer = await ask({
    title: `Save the changes to ${view.name}?`,
    text: "They are lost if you do not.",
    buttons: [["discard", "Don’t Save"], [null, "Cancel"], ["save", "Save"]],
  });
  return answer === "save" ? save() : answer === "discard";
}

async function close() {
  if (await mayClose()) await invoke("close_window");
}

/** Quitting asks every window before any of them closes. */
async function review() {
  await invoke("review_answer", { agreed: await mayClose() });
}

/** Quitting waits for an answer, so there has to be one whatever goes wrong. */
const refuseToQuit = () => invoke("review_answer", { agreed: false });

// What a menu item, a button or a shortcut does

const here = {
  show, toast,
  view: () => view,
  rows,
};

const actions = {
  save, "save-as": saveAs, revert, close, review,
  undo: () => step("undo"),
  redo: () => step("redo"),
  copy, paste,
  cut: async () => { await copy(); await remove(); },
  delete: remove,
  "select-all": grid.selectAll,
  "delete-column": async () => {
    if (menuColumn) await show(await invoke("delete_column", { column: menuColumn }));
    menuColumn = null;
  },
  find: () => openFind("find"),
  "find-replace": () => openFind("replacement"),
  "find-next": () => find("next"),
  "find-previous": () => find("previous"),
  duplicates: () => duplicates(here),
  pota: () => pota(here),
  qrz: () => qrz(here),
};
const TEXT = new Set(["undo", "redo", "cut", "copy", "paste", "select-all", "delete"]);
const ANY_TIME = new Set(["close", "review"]);

export function act(id) {
  const forLog = (id === "undo" || id === "redo") && inFindBar();
  if (TEXT.has(id) && textField() && !forLog) return editText(id).catch(showProblem);
  if (modalOpen()) {
    // The question already on screen comes first, as a sheet does on the Mac.
    return id === "review" ? refuseToQuit() : undefined;
  }
  if (!view && !ANY_TIME.has(id)) return undefined;
  return inTurn(actions[id], id === "review" ? refuseToQuit : undefined);
}

grid.handle({
  error: showProblem,
  change: changed,
  select: tellMenu,
  sort: (column) => inTurn(async () =>
    show(await invoke("sort", { column }), { keepSelection: false })),
  remove: () => inTurn(remove),
  edited: (next) => inTurn(() => { if (next) return grid.edit(...next); }),
  rowMenu: () => inTurn(() => invoke("popup_rows", { count: grid.selection.size })),
  columnMenu: (column) => inTurn(() => {
    menuColumn = column;
    return invoke("popup_column", { column });
  }),
});

for (const button of document.querySelectorAll("[data-action]")) {
  button.addEventListener("click", () => act(button.dataset.action));
}
$("open").addEventListener("click", () => invoke("menu_action", { id: "open" }));
$("find").addEventListener("input", () => inTurn(() => find("stay")));
$("findbar").addEventListener("submit", (event) => event.preventDefault());
$("findbar").addEventListener("keydown", (event) => {
  if (event.key === "Escape") closeFind();
  else if (event.key === "Enter" && event.target === $("find")) act(event.shiftKey ? "find-previous" : "find-next");
  else if (event.key === "Enter" && event.target === $("replacement")) inTurn(() => replace(false));
  else return;
  event.preventDefault();
});
$("replace").addEventListener("click", () => inTurn(() => replace(false)));
$("replace-all").addEventListener("click", () => inTurn(() => replace(true)));
$("previous").addEventListener("click", () => act("find-previous"));
$("next").addEventListener("click", () => act("find-next"));
$("done").addEventListener("click", closeFind);
findButtons(0);

for (const event of ["focusin", "focusout"]) document.addEventListener(event, () => setTimeout(tellMenu));
window.addEventListener("focus", tellMenu);
window.addEventListener("unhandledrejection", (event) => showProblem(event.reason));

// Listening before looking, so that a log opened in between is not missed.
await listen("action", act);
await listen("opened", () => inTurn(load));
const { mac } = await load();
if (!mac) useShortcuts(act);
tellMenu();
