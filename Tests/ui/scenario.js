// Drives the real window: real web view, real Rust, real files. Run by Scripts/ui-test.sh,
// which replaces FOLDER. System panels and native menus are not covered; their choices are
// fed in through `test_pick` and the "action" event a menu item sends.
(async () => {
  const { invoke } = window.__TAURI__.core;
  const FOLDER = "@FOLDER@";
  const report = [];
  let failed = 0;
  const $ = (id) => document.getElementById(id);
  const pause = (ms) => new Promise((go) => setTimeout(go, ms));
  const until = async (what, test) => {
    for (let tries = 0; tries < 200; tries++) {
      const value = await test();
      if (value) return value;
      await pause(20);
    }
    throw new Error(`timed out waiting for ${what}`);
  };
  const same = (what, got, wanted) => {
    const ok = JSON.stringify(got) === JSON.stringify(wanted);
    if (!ok) failed++;
    report.push(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `\n       got    ${JSON.stringify(got)}\n       wanted ${JSON.stringify(wanted)}`}`);
  };
  const cell = (row, column) => document.querySelector(`.row[data-row="${row}"] .cell[data-column="${column}"]`);
  const text = (row, column) => cell(row, column)?.textContent;
  const action = async (id) => {
    await invoke("menu_action", { id });
    await pause(60);
  };
  const key = (target, name, more = {}) =>
    target.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...more }));
  const at = (element) => {
    const box = element.getBoundingClientRect();
    return { clientX: box.left + 5, clientY: box.top + 5, bubbles: true, cancelable: true, button: 0 };
  };
  const click = (row, more = {}) => {
    const target = cell(row, "CALL");
    target.dispatchEvent(new MouseEvent("mousedown", { ...at(target), buttons: 1, ...more }));
    window.dispatchEvent(new MouseEvent("mouseup"));
  };
  const open = async (row, column) => {
    const target = await until(`cell ${row} ${column}`, () => cell(row, column));
    target.dispatchEvent(new MouseEvent("dblclick", at(target)));
    return until("the editor", () => document.querySelector(".editor"));
  };
  const type = (field, value) => {
    field.focus();
    field.select();
    document.execCommand("insertText", false, value);
  };
  const dialog = (title) => until(`a dialog saying "${title}"`, () => {
    const shown = [...document.querySelectorAll("dialog[open]")].at(-1);
    return shown?.querySelector("h2").textContent.includes(title) ? shown : null;
  });
  const press = async (box, label) => {
    [...box.querySelectorAll("button")].find((b) => b.textContent === label).click();
    await pause(80);
  };
  const selected = () => [...document.querySelectorAll(".row[aria-selected=true]")].map((r) => +r.dataset.row);
  const onDisk = (name) => invoke("test_read", { path: `${FOLDER}/${name}` });
  const dirty = async () => (await invoke("screen")).log.dirty;
  const calls = () => [0, 1, 2].map((row) => text(row, "CALL"));

  try {
    const original = await onDisk("log.adi");
    await until("the grid", () => text(0, "CALL"));
    same("the first rows are drawn", calls(), ["W1ABC", "K2XYZ", "N0AA"]);
    same("a line break is drawn as a mark", text(1, "NOTES"), "one↵two");
    same("the warning banner stays away", $("banner").hidden, true);

    // Editing
    let field = await open(0, "CALL");
    key(field, "Enter");
    await until("the editor to close", () => !document.querySelector(".editor"));
    same("opening a cell and leaving it is not an edit", await dirty(), false);

    field = await open(1, "NOTES");
    same("the editor holds the line break", field.value, "one\ntwo");
    key(field, "Enter");
    await pause(80);
    same("a value with a line break is not changed by looking", await dirty(), false);

    field = await open(0, "CALL");
    type(field, "W1AW");
    key(field, "Escape");
    await pause(80);
    same("Escape gives up the edit", [text(0, "CALL"), await dirty()], ["W1ABC", false]);

    field = await open(0, "CALL");
    type(field, "W1AW");
    key(field, "Tab");
    field = await until("the next cell", () => document.querySelector(".editor[aria-label^=BAND]"));
    await until("the edit to show", () => text(0, "CALL") === "W1AW");
    same("Tab commits and opens the next cell", field.getAttribute("aria-label"), "BAND, row 1");
    type(field, "40m");
    // Not confirmed: the menu has to finish it.
    await action("save");
    same("Save includes the cell still being typed in", await onDisk("log.adi"),
      original.replace("<CALL:5>W1ABC <BAND:3>20m", "<CALL:4>W1AW <BAND:3>40m"));
    same("and leaves the log clean", await dirty(), false);

    field = await open(1, "NOTES");
    type(field, "one\nthree");
    key(field, "Enter");
    await until("the edit", () => text(1, "NOTES") === "one↵three");
    await action("save");
    same("an edited value keeps the file's kind of line break",
      (await onDisk("log.adi")).includes("<NOTES:10>one\r\nthree"), true);

    for (let undo = 0; undo < 3; undo++) await action("undo");
    await action("save");
    same("undoing everything gives back the original bytes", await onDisk("log.adi"), original);
    await action("redo");
    await until("redo", () => text(0, "CALL") === "W1AW");
    await action("undo");

    // Sorting
    const title = document.querySelector("#header .cell[data-column=CALL]");
    title.click();
    await until("the sort", () => text(0, "CALL") === "K2XYZ");
    same("a header click sorts", calls(), ["K2XYZ", "N0AA", "W1ABC"]);
    document.querySelector("#header .cell[data-column=CALL]").click();
    await until("the other way", () => text(0, "CALL") === "W1ABC");
    same("and shows which way", document.querySelector("#header .cell[data-column=CALL]").getAttribute("aria-sort"), "descending");
    await action("undo");
    await action("undo");
    await until("the file's order", () => text(1, "CALL") === "K2XYZ");
    same("undo takes the arrow away", document.querySelector("[aria-sort]"), null);

    // Selecting, the clipboard, deleting
    click(0);
    click(2, { shiftKey: true });
    same("shift-click selects a run", selected(), [0, 1, 2]);
    click(1, { metaKey: true });
    same("command-click takes one out", selected(), [0, 2]);
    await action("copy");
    same("rows are copied as ADIF", await invoke("clipboard_read"),
      original.split("<EOH>\n")[1].split("\n").filter((line) => /W1ABC|N0AA/.test(line)).join("\n") + "\n");
    await action("delete");
    await until("the delete", () => text(0, "CALL") === "K2XYZ");
    same("nothing is selected after a delete", selected(), []);
    await action("paste");
    await until("the paste", () => text(1, "CALL") === "W1ABC");
    same("pasted rows go at the end and are selected", [calls(), selected()], [["K2XYZ", "W1ABC", "N0AA"], [1, 2]]);
    await action("undo");
    await action("undo");
    await until("the rows back", () => text(0, "CALL") === "W1ABC");
    await invoke("clipboard_write", { text: "just some words" });
    await action("paste");
    same("words are not QSOs", [await dirty(), $("toast").textContent], [false, "The clipboard holds no QSOs."]);
    $("grid").focus();
    click(0);
    key($("grid"), "ArrowDown");
    key($("grid"), "ArrowDown", { shiftKey: true });
    same("arrow keys move and extend", selected(), [1, 2]);
    key($("grid"), "Delete");
    await until("the delete key", () => $("count").textContent === "1 QSO");
    await action("undo");
    await action("select-all");
    same("Select All selects the rows", selected(), [0, 1, 2]);

    // Text in a field, from the same menu items
    await action("find");
    type($("find"), "abc");
    await action("select-all");
    await action("cut");
    same("Cut in a text field cuts the text", [$("find").value, await invoke("clipboard_read")], ["", "abc"]);
    await action("paste");
    same("Paste in a text field pastes text", $("find").value, "abc");

    await invoke("clipboard_write", { text: "secret\r\n" });
    await action("select-all");
    await action("paste");
    same("and leaves the end of the line behind", $("find").value, "secret");
    field = await open(1, "NOTES");
    await action("select-all");
    await action("cut");
    await action("paste");
    same("a cell keeps its line breaks through Cut and Paste", field.value, "one\ntwo");
    key(field, "Escape");
    await pause(80);

    // Dragging a column while a cell is open
    field = await open(0, "BAND");
    type(field, "70cm");
    const grip = document.querySelector("#header .cell[data-column=CALL] .grip");
    // The header captures the pointer, so everything after the press goes to it.
    const pointer = (name, x) => (name === "pointerdown" ? grip : $("header")).dispatchEvent(
      new PointerEvent(name, { bubbles: true, cancelable: true, button: 0, clientX: x }));
    const place = field.style.left;
    pointer("pointerdown", 100);
    pointer("pointermove", 150);
    pointer("pointerup", 150);
    await pause(60);
    same("a cell being typed in survives a column drag, and moves with it",
      [field.isConnected, field.value, parseFloat(field.style.left) - parseFloat(place)], [true, "70cm", 50]);
    key(field, "Escape");
    await pause(80);
    same("with nothing changed", await dirty(), false);

    // Find and replace
    type($("find"), "0m");
    await until("the count", () => $("found").textContent === "1 of 2");
    await action("find-next");
    same("Find Next moves on", [$("found").textContent, selected()], ["2 of 2", [1]]);
    await action("find-next");
    same("and wraps", [$("found").textContent, selected()], ["1 of 2", [0]]);
    $("replacement").value = "5m";
    $("replace").click();
    await until("the replace", () => text(0, "BAND") === "25m");
    same("Replace changes the selected row and goes to the next", [text(1, "BAND"), selected()], ["40m", [1]]);
    $("replace-all").click();
    await until("the report", () => $("found").textContent === "Replaced in 1 QSO");
    $("find").focus();
    await action("undo");
    await action("undo");
    await until("undo from the find bar", () => text(0, "BAND") === "20m");
    type($("find"), "zzz");
    await until("not found", () => $("found").textContent === "Not found");
    $("done").click();
    same("nothing is left changed", await dirty(), false);

    // Signing out of Windows
    if (navigator.platform.startsWith("Win")) {
      const signOut = () => invoke("test_sign_out");
      const no = "log.adi has changes that have not been saved.";
      same("signing out is fine with nothing to lose", await signOut(), null);
      field = await open(0, "CALL");
      type(field, "W1AW");
      await until("signing out to be held for a cell being typed in", async () => (await signOut()) === no);
      key(field, "Enter");
      await until("the edit", () => text(0, "CALL") === "W1AW");
      same("signing out is held for an edit, with the reason", await signOut(), no);
      await action("undo");
      await until("the undo", () => text(0, "CALL") === "W1ABC");
      same("and fine again once there is none", await signOut(), null);
    }

    // The menu bar, by its shortcuts (Mac)
    if (navigator.platform.startsWith("Mac")) {
      const menu = (id) => invoke("test_menu", { id });
      const items = { "\u0008": "delete", z: "undo", Z: "redo", a: "select-all", c: "copy", x: "cut", v: "paste", f: "find-replace" };
      // The menu bar follows the page a little later, and drops a shortcut whose item is
      // still grey. No hand is that quick; this script is.
      const command = async (name, more = {}) => {
        await until(`${items[name]} to be on in the menu`, async () => (await menu(items[name]))[1]);
        await invoke("test_key", { key: name, shift: false, option: false, ...more });
        await pause(120);
      };
      // What a shortcut does can take a slow machine longer than that. One that does
      // nothing still fails, five seconds later.
      const comes = async (what, got, wanted) => {
        for (let wait = 0; wait < 100 && JSON.stringify(await got()) !== JSON.stringify(wanted); wait++) await pause(50);
        same(what, await got(), wanted);
      };
      const count = () => $("count").textContent;
      $("grid").focus();
      click(1);
      await pause(80);
      same("nothing to undo is greyed out", await menu("undo"), ["Undo", false]);
      await invoke("context", { context: { turn: 0, text: true, selection: false, modal: false } });
      same("the menu ignores old news", await menu("undo"), ["Undo", false]);
      await command("\u0008");
      await comes("Command-Delete deletes one row, once", count, "2 QSOs");
      await comes("Undo says what it will undo", () => menu("undo"), ["Undo Delete QSO", true]);
      await comes("Delete waits for a selection", () => menu("delete"), ["Delete", false]);
      await command("z");
      await comes("Command-Z", count, "3 QSOs");
      await comes("Redo says what it will redo", () => menu("redo"), ["Redo Delete QSO", true]);
      await command("Z", { shift: true });
      await comes("Shift-Command-Z", count, "2 QSOs");
      await command("z");
      await comes("and Command-Z again", count, "3 QSOs");
      await command("a");
      await until("every row", () => selected().length === 3);
      await command("c");
      await comes("Command-C copies rows", async () => (await invoke("clipboard_read")).match(/<EOR>/g)?.length, 3);
      await command("f", { option: true });
      await comes("Option-Command-F goes to the replace field", () => document.activeElement.id, "replacement");
      type($("replacement"), "abc");
      await command("a");
      await command("x");
      await until("the cut", () => $("replacement").value === "");
      await command("v");
      await until("the first paste", () => $("replacement").value === "abc");
      await command("v");
      await comes("Command-A, X and V edit text, once each", () => $("replacement").value, "abcabc");
      $("done").click();
      field = await open(0, "CALL");
      type(field, "W1AW");
      await command("z");
      await comes("Command-Z in a cell undoes the typing", () => field.value, "W1ABC");
      await command("Z", { shift: true });
      await comes("Shift-Command-Z in a cell brings it back", () => field.value, "W1AW");
      for (const letter of "/QRP") document.execCommand("insertText", false, letter);
      await command("z");
      await comes("a run of typing is one step", () => field.value, "W1AW");
      await command("z");
      await command("z");
      await command("z");
      await pause(500);
      same("undoing past the start leaves the cell, the find bar and the keyboard alone",
        [field.value, $("replacement").value, document.activeElement === field], ["W1ABC", "abcabc", true]);
      key(field, "Escape");
      await pause(80);
      same("and none of that is left behind", await dirty(), false);

      // The right-click menus, as AppKit shows them
      const rightClick = async (target, item) => {
        await invoke("test_popup", { item });
        target.dispatchEvent(new MouseEvent("mousedown", { ...at(target), button: 2 }));
        target.dispatchEvent(new MouseEvent("contextmenu", { ...at(target), button: 2 }));
        await pause(1200);
      };
      click(0);
      await rightClick(cell(2, "CALL"), 4);
      same("right-click Delete takes the row under the pointer, not the old selection",
        [$("count").textContent, text(0, "CALL"), text(1, "CALL")], ["2 QSOs", "W1ABC", "K2XYZ"]);
      await command("z");
      const columns = () => [...document.querySelectorAll("#header [data-column]")].map((c) => c.dataset.column);
      const before = columns();
      await rightClick(document.querySelector("#header [data-column=MODE]"), 0);
      same("right-click on a header deletes that column", columns(), before.filter((name) => name !== "MODE"));
      await command("z");
      same("and undo puts it back in its place", columns(), before);
    }

    // The shortcuts of Windows and Linux. The page's half of them, at least.
    const { shortcutFor } = await import("./common.js");
    const ctrl = (key, more = {}) => shortcutFor(new KeyboardEvent("keydown", { key, ctrlKey: true, ...more }));
    same("Ctrl shortcuts mean what the menu says",
      [ctrl("s"), ctrl("S", { shiftKey: true }), ctrl("z"), ctrl("Z", { shiftKey: true }), ctrl("y"),
        ctrl("Backspace"), ctrl("e"), shortcutFor(new KeyboardEvent("keydown", { key: "s" }))],
      ["save", "save-as", "undo", "redo", "redo", "delete", null, null]);
    same("whatever alphabet the keyboard has, unless it only moves the letters",
      [ctrl("ы", { code: "KeyS" }), ctrl("Я", { code: "KeyZ", shiftKey: true }), ctrl("'", { code: "KeyQ" })],
      ["save", "redo", null]);

    // Duplicates
    await action("select-all");
    await action("copy");
    await action("paste");
    await until("six rows", () => $("count").textContent === "6 QSOs");
    await action("duplicates");
    await press(await dialog("Which fields"), "Find Duplicates");
    const found = await dialog("3 duplicate QSOs found.");
    same("each duplicate says what it repeats", found.querySelector(".list label").textContent.trim(),
      "#4  W1ABC · 20m · FT8 · 20260210  (same as #1)");
    found.querySelector("input").click();
    await press(found, "Delete");
    await until("four rows", () => $("count").textContent === "4 QSOs");
    same("an unticked duplicate is kept", text(3, "CALL"), "W1ABC");
    await action("undo");
    await action("undo");

    // POTA
    await action("pota");
    let box = await dialog("Stamp a park");
    type(box.querySelector("input"), "US-1234, US-5678");
    await invoke("test_pick", { path: `${FOLDER}/out` });
    await press(box, "Continue");
    await press(await dialog("already has a park reference"), "Keep Existing");
    box = await dialog("Write 2 files to out?");
    const names = [...box.querySelectorAll("input")];
    same("names follow POTA's convention", names.map((n) => n.value),
      ["WW8L@US-1234 20260209.adi", "WW8L@US-5678 20260209.adi"]);
    names[1].value = names[0].value;
    await press(box, "Write");
    await press(await dialog("both called"), "OK");
    box = await dialog("Write 2 files to out?");
    same("a refused name comes back as typed", box.querySelectorAll("input")[1].value, "WW8L@US-1234 20260209.adi");
    box.querySelectorAll("input")[1].value = "second.adi";
    await press(box, "Write");
    const stamped = await until("the files", () => onDisk("out/second.adi").catch(() => null));
    same("the park is on the rows without one, and only there",
      [stamped.match(/US-5678/g).length, stamped.includes("US-9999")], [2, true]);
    same("the open log is not touched", [await dirty(), await onDisk("log.adi")], [false, original]);

    await action("pota");
    box = await dialog("Stamp a park");
    type(box.querySelector("input"), "nonsense");
    await press(box, "Continue");
    await press(await dialog("does not look like"), "Cancel");

    // QRZ, up to the point where it would need the network
    await action("qrz");
    await press(await dialog("No QRZ account"), "Cancel");

    // Saving when something else has written to the file
    await invoke("test_write", { path: `${FOLDER}/log.adi`, text: `${original}\n` });
    field = await open(0, "CALL");
    type(field, "K1TTT");
    await action("save");
    await press(await dialog("has been changed"), "Cancel");
    same("Cancel leaves the other version alone", [await onDisk("log.adi"), await dirty()], [`${original}\n`, true]);

    // Closing and quitting with unsaved changes
    await action("close");
    await press(await dialog("Save the changes"), "Cancel");
    same("Cancel keeps the window", text(0, "CALL"), "K1TTT");
    await action("quit");
    box = await dialog("Save the changes");
    await action("save");
    same("the menu waits while a question is up", document.querySelectorAll("dialog").length, 1);
    await press(box, "Cancel");
    same("Cancel stops the quit", await dirty(), true);

    await invoke("test_pick", { path: `${FOLDER}/copy.adi` });
    await action("save-as");
    await until("the copy", async () => !(await dirty()));
    same("Save As writes the edit to the new file", await onDisk("copy.adi"), original.replace("<CALL:5>W1ABC", "<CALL:5>K1TTT"));
    same("and the window moves to it", (await invoke("screen")).log.name, "copy.adi");

    field = await open(0, "CALL");
    type(field, "XX9XX");
    await action("revert");
    await press(await dialog("Go back to"), "Revert");
    await until("the revert", () => text(0, "CALL") === "K1TTT");

    // An undo with nothing left to undo, before the last one's cells have come
    field = await open(0, "CALL");
    type(field, "XX9XX");
    key(field, "Enter");
    await until("the edit", () => text(0, "CALL") === "XX9XX");
    document.querySelector("#header .cell[data-column=CALL]").click();
    await until("the sort", () => text(0, "CALL") !== "XX9XX");
    for (let undo = 0; undo < 6; undo++) invoke("menu_action", { id: "undo" });
    await pause(300);
    same("undoing too often leaves the right cells on the screen", calls(), ["K1TTT", "K2XYZ", "N0AA"]);

    // Settings, closed and opened again
    const windows = async () => (await invoke("test_windows")).sort();
    for (const time of ["", " a second time"]) {
      await action("settings");
      await until("the Settings window", async () => (await windows()).includes("settings"));
      await until(`Settings to own the menu${time}`, async () => {
        await invoke("test_eval", { label: "settings", script: "document.getElementById('password')?.focus()" });
        const [save, paste] = [await invoke("test_menu", { id: "save" }), await invoke("test_menu", { id: "paste" })];
        return !save[1] && paste[1];
      });
      same(`the menu follows Settings${time}`, true, true);
      await invoke("test_eval", { label: "settings", script: "window.__TAURI__.core.invoke('close_window')" });
      await until("Settings to close", async () => !(await windows()).includes("settings"));
    }

    // Two windows
    const mine = (await windows())[0];
    await Promise.all([0, 1, 1, 1].map((index) => invoke("open_recent", { index })));
    await until("the other window", async () => (await windows()).length === 2);
    await pause(1200);
    same("asking for one file many times opens it once", (await windows()).length, 2);
    const other = (await windows()).find((label) => label !== mine);

    await action("pota");
    box = await dialog("Stamp a park");
    type(box.querySelector("input"), "US-1234");
    await invoke("test_pick", { path: FOLDER });
    await press(box, "Continue");
    await press(await dialog("already has a park reference"), "Keep Existing");
    box = await dialog("Write this file");
    box.querySelector("input").value = "log.adi";
    const before = await onDisk("log.adi");
    await press(box, "Write");
    await press(await dialog("is open in another window"), "OK");
    await press(await dialog("Write this file"), "Cancel");
    same("a stamp does not write over a log open in another window", await onDisk("log.adi"), before);

    // Quitting asks again about a window edited after it answered. The other window
    // answers through a script of its own.
    const there = (script) => invoke("test_eval", { label: other, script });
    await there(`window.__TAURI__.core.invoke("set_value",
      { row: 0, column: "CALL", value: "A1A", revision: 0 }).then(() => location.reload())`);
    await pause(800);
    field = await open(0, "CALL");
    type(field, "A2A");
    key(field, "Enter");
    await until("the edit", () => text(0, "CALL") === "A2A");
    await action("quit");
    await press(await dialog("Save the changes"), "Don’t Save");
    field = await open(0, "CALL");
    type(field, "A3A");
    key(field, "Enter");
    await until("the later edit", () => text(0, "CALL") === "A3A");
    await there(`[...document.querySelectorAll("dialog[open] button")]
      .find((b) => b.textContent.startsWith("Don")).click()`);
    await press(await dialog("Save the changes"), "Cancel");
    same("quitting asks again about an edit made after the answer", text(0, "CALL"), "A3A");

    // What the page is not allowed to do
    const refused = [];
    addEventListener("securitypolicyviolation", (event) => refused.push(event.effectiveDirective));
    await fetch("http://127.0.0.1:9/").catch(() => {});
    new Image().src = "http://127.0.0.1:9/x.png";
    await pause(150);
    same("the page cannot connect to anything", refused.sort(), ["connect-src", "img-src"]);
    const plugin = await invoke("plugin:dialog|open", { options: {} }).then(() => "allowed", () => "refused");
    same("or use a plugin's commands", plugin, "refused");
  } catch (error) {
    failed++;
    report.push(`FAIL ${error.message ?? JSON.stringify(error)}\n       ${document.querySelector("dialog[open] h2")?.textContent ?? "no dialog"} (${document.visibilityState}, ${document.hasFocus() ? "in" : "not in"} front)`);
  }
  report.push(failed ? `${failed} failed` : `All ${report.length} passed`);
  await invoke("test_done", { passed: failed === 0, report: report.join("\n") });
})();
