// The same, for a log of 100,000 QSOs (§14). Times are reported, and only a hang fails.
(async () => {
  const { invoke } = window.__TAURI__.core;
  const grid = document.getElementById("grid");
  const report = [];
  const pause = (ms) => new Promise((go) => setTimeout(go, ms));
  const call = (row) => document.querySelector(`.row[data-row="${row}"] .cell[data-column=CALL]`)?.textContent;
  const timed = async (what, act, done) => {
    const start = performance.now();
    await act();
    while (!done()) {
      if (performance.now() - start > 10000) throw new Error(`${what} did not finish`);
      await pause(4);
    }
    report.push(`${what}: ${Math.round(performance.now() - start)} ms`);
  };
  let passed = true;
  try {
    while (!call(0)) await pause(20);
    await timed("jump to the last row", () => { grid.scrollTop = grid.scrollHeight; }, () => call(99999) === "W99999");
    report.push(`rows drawn: ${document.querySelectorAll(".row").length}`);
    await timed("sort", () => document.querySelector("#header .cell[data-column=RST]").click(),
      () => document.querySelector("[aria-sort]") && call(99999));
    await timed("undo the sort", () => invoke("menu_action", { id: "undo" }), () => call(99999) === "W99999");
    await timed("find", async () => {
      await invoke("menu_action", { id: "find" });
      await pause(50);
      document.execCommand("insertText", false, "W54321");
    }, () => document.getElementById("found").textContent === "1 of 1" && call(54321));
    await timed("select every row", async () => {
      grid.focus();
      await invoke("menu_action", { id: "select-all" });
    }, () => document.querySelectorAll(".row[aria-selected=true]").length > 5);
    await timed("delete every row", () => invoke("menu_action", { id: "delete" }),
      () => document.getElementById("count").textContent === "0 QSOs");
    await timed("bring them back", () => invoke("menu_action", { id: "undo" }), () => call(0) === "W0");
  } catch (error) {
    passed = false;
    // A covered window is not drawn, which is the first thing to rule out.
    report.push(`FAIL ${error.message} (${document.visibilityState}, ${document.hasFocus() ? "in" : "not in"} front, scrolled to ${grid.scrollTop} of ${grid.scrollHeight})`);
  }
  await invoke("test_done", { passed, report: report.join("\n") });
})();
