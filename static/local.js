// Progress tracking for visitors who are not signed in.
//
// Ticks are kept in this browser (localStorage). The visitor can also save a
// progress file on their computer and load it back later. In Chrome and Edge
// the chosen file is kept up to date after every tick; other browsers download
// a fresh copy each time "Save progress file" is pressed.
(function () {
  "use strict";

  var STORAGE_KEY = "pwq-progress-v1";
  var FILE_NAME = "pattern-progress.json";
  var HEATMAP_DAYS = 84;
  var DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
  var known = null;

  // ---- dates -------------------------------------------------------------

  function dayString(d) {
    return String(d.getFullYear()).padStart(4, "0") + "-" +
      String(d.getMonth() + 1).padStart(2, "0") + "-" +
      String(d.getDate()).padStart(2, "0");
  }
  function parseDay(s) {
    var parts = s.split("-").map(Number);
    return new Date(parts[0], parts[1] - 1, parts[2]);
  }
  function isValidDay(s) {
    return DATE_RE.test(s) && dayString(parseDay(s)) === s;
  }
  function addDays(d, n) {
    var c = new Date(d.getFullYear(), d.getMonth(), d.getDate());
    c.setDate(c.getDate() + n);
    return c;
  }

  // Same rules as the server: a streak counts today, or still counts
  // yesterday's run until today ends.
  function streaks(map, todayStr) {
    var days = Array.from(new Set(Object.values(map))).sort();
    var set = new Set(days);
    var longest = 0, run = 0, prev = null;
    days.forEach(function (s) {
      run = prev !== null && dayString(addDays(parseDay(prev), 1)) === s ? run + 1 : 1;
      if (run > longest) longest = run;
      prev = s;
    });
    var today = parseDay(todayStr);
    var solvedToday = set.has(todayStr);
    var cursor = solvedToday ? today : addDays(today, -1);
    var current = 0;
    while (set.has(dayString(cursor))) {
      current += 1;
      cursor = addDays(cursor, -1);
    }
    return { current: current, longest: longest, solvedToday: solvedToday };
  }

  // ---- storage -----------------------------------------------------------

  // Keep only known question ids with a valid date, so a bad file can't break the page.
  function clean(map, knownSet) {
    var out = {};
    if (!map || typeof map !== "object" || Array.isArray(map)) return out;
    var activeKnown = knownSet === undefined ? known : knownSet;
    Object.keys(map).forEach(function (id) {
      var day = map[id];
      if (!id || (activeKnown && !activeKnown.has(id))) return;
      if (typeof day === "string" && isValidDay(day)) out[id] = day;
    });
    return out;
  }

  // Returns the solved map from a progress file, or null if it isn't one.
  function parseFile(text, knownSet) {
    try {
      var data = JSON.parse(text);
      if (
        !data ||
        typeof data !== "object" ||
        Array.isArray(data) ||
        !data.solved ||
        typeof data.solved !== "object" ||
        Array.isArray(data.solved)
      ) {
        return null;
      }
      return clean(data.solved, knownSet);
    } catch (e) {
      return null;
    }
  }

  // For tests in Node.
  if (typeof module !== "undefined") module.exports = { streaks: streaks, parseFile: parseFile };

  if (typeof document === "undefined") return;
  var catalogEl = document.getElementById("pwq-catalog");
  if (!catalogEl) return;
  var catalog = JSON.parse(catalogEl.textContent);
  known = new Set();
  var total = 0;
  catalog.patterns.forEach(function (p) {
    p.questions.forEach(function (id) { known.add(id); });
    total += p.questions.length;
  });

  var canPick = typeof window.showSaveFilePicker === "function" &&
    typeof window.showOpenFilePicker === "function";
  var fileTypes = [{ description: "Progress file", accept: { "application/json": [".json"] } }];

  var solved = readLocal();
  var fileHandle = null;
  var writing = false;
  var writeQueued = false;

  function readLocal() {
    try {
      var raw = localStorage.getItem(STORAGE_KEY);
      return raw ? clean(JSON.parse(raw).solved) : {};
    } catch (e) {
      return {};
    }
  }

  function writeLocal() {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify({ solved: solved }));
    } catch (e) {
      setStatus("This browser wouldn't save your ticks. Save a progress file to keep them.");
    }
  }

  function fileText() {
    return JSON.stringify({
      app: "pattern-wise-questions",
      version: 1,
      saved_at: new Date().toISOString(),
      solved: solved,
    }, null, 2);
  }

  // A tiny IndexedDB store so Chrome and Edge remember which file to reconnect to.
  function withStore(mode, fn) {
    return new Promise(function (resolve, reject) {
      if (!window.indexedDB) return reject(new Error("no indexedDB"));
      var open = indexedDB.open("pwq", 1);
      open.onupgradeneeded = function () { open.result.createObjectStore("handles"); };
      open.onerror = function () { reject(open.error); };
      open.onsuccess = function () {
        var tx = open.result.transaction("handles", mode);
        var req = fn(tx.objectStore("handles"));
        tx.oncomplete = function () { resolve(req && req.result); };
        tx.onerror = function () { reject(tx.error); };
      };
    });
  }
  function rememberHandle(h) {
    return withStore("readwrite", function (s) { return s.put(h, "file"); }).catch(function () {});
  }
  function forgetHandle() {
    return withStore("readwrite", function (s) { return s.delete("file"); }).catch(function () {});
  }
  function storedHandle() {
    return withStore("readonly", function (s) { return s.get("file"); }).catch(function () { return null; });
  }

  async function writeFile() {
    if (!fileHandle) return;
    if (writing) {
      writeQueued = true;
      return;
    }
    writing = true;
    try {
      do {
        writeQueued = false;
        var handle = fileHandle;
        if (!handle) break;
        var w = await handle.createWritable();
        await w.write(fileText());
        await w.close();
        setStatus("Saved in this browser and in " + handle.name + ".");
      } while (writeQueued && fileHandle);
    } catch (e) {
      fileHandle = null;
      writeQueued = false;
      setStatus("Couldn't write to your progress file. Press Save progress file to pick it again.");
    } finally {
      writing = false;
    }
  }

  function download() {
    var blob = new Blob([fileText()], { type: "application/json" });
    var a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = FILE_NAME;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(function () { URL.revokeObjectURL(a.href); }, 1000);
    setStatus("Downloaded " + FILE_NAME + ". Save a fresh copy after you solve more.");
  }

  // ---- rendering ---------------------------------------------------------

  function setStatus(text) {
    var el = document.getElementById("pf-status");
    if (el) el.textContent = text;
  }
  function setText(id, text) {
    var el = document.getElementById(id);
    if (el) el.textContent = text;
  }
  function setBar(bar, done, all) {
    if (!bar) return;
    var fill = bar.querySelector(".fill");
    bar.setAttribute("aria-valuenow", String(done));
    bar.setAttribute("aria-valuemax", String(all));
    if (fill) {
      fill.style.width = (all ? (done * 100) / all : 0).toFixed(1) + "%";
      fill.classList.toggle("complete", all > 0 && done === all);
    }
  }
  function formatDay(s) {
    return parseDay(s).toLocaleDateString(undefined, { month: "short", day: "numeric" });
  }

  function renderRows() {
    document.querySelectorAll(".check.local").forEach(function (btn) {
      var id = btn.getAttribute("data-qid");
      var day = solved[id];
      var row = btn.closest(".q-row");
      btn.setAttribute("aria-pressed", day ? "true" : "false");
      btn.title = day ? "Mark as not solved" : "Mark as solved";
      var label = btn.querySelector(".visually-hidden");
      if (label) label.textContent = day ? "Solved" : "Not solved";
      if (!row) return;
      row.classList.toggle("solved", !!day);
      var main = row.querySelector(".q-main");
      var tag = row.querySelector(".solved-on");
      if (day && main) {
        if (!tag) {
          tag = document.createElement("span");
          tag.className = "solved-on";
          main.appendChild(tag);
        }
        tag.textContent = "solved " + formatDay(day);
      } else if (tag) {
        tag.remove();
      }
    });
  }

  function renderPatterns() {
    catalog.patterns.forEach(function (p) {
      var box = document.getElementById("pp-" + p.id);
      if (!box) return;
      var done = p.questions.filter(function (id) { return solved[id]; }).length;
      var count = box.querySelector(".pp-count");
      if (count) count.textContent = done + " / " + p.questions.length;
      setBar(box.querySelector(".bar"), done, p.questions.length);
    });
  }

  function renderStats() {
    var todayStr = dayString(new Date());
    var n = Object.keys(solved).length;
    var s = streaks(solved, todayStr);
    setText("ls-solved", String(n));
    setText("ls-pct", (total ? Math.floor((n * 100) / total) : 0) + "% of the sheet");
    setBar(document.getElementById("ls-bar"), n, total);
    setText("ls-current", String(s.current));
    setText("ls-current-unit", s.current === 1 ? " day" : " days");
    setText("ls-longest", String(s.longest));
    setText("ls-longest-unit", s.longest === 1 ? " day" : " days");
    setText("ls-streak-hint", s.solvedToday ? "You've solved one today." :
      s.current > 0 ? "Solve one today to keep it going." : "Solve a question to start a streak.");
    var card = document.getElementById("ls-streak-card");
    if (card) card.classList.toggle("active", s.current > 0);

    var grid = document.getElementById("ls-heatmap");
    if (!grid) return;
    var perDay = {};
    Object.values(solved).forEach(function (d) { perDay[d] = (perDay[d] || 0) + 1; });
    var today = parseDay(todayStr);
    var start = addDays(today, -(HEATMAP_DAYS - 1));
    var pad = (start.getDay() + 6) % 7; // start the first column on a Monday
    var frag = document.createDocumentFragment();
    for (var i = 0; i < pad; i++) {
      var p = document.createElement("span");
      p.className = "cell pad";
      frag.appendChild(p);
    }
    for (var k = 0; k < HEATMAP_DAYS; k++) {
      var day = addDays(start, k);
      var key = dayString(day);
      var c = perDay[key] || 0;
      var level = c === 0 ? 0 : c === 1 ? 1 : c === 2 ? 2 : c <= 4 ? 3 : 4;
      var cell = document.createElement("span");
      cell.className = "cell l" + level + (key === todayStr ? " today" : "");
      cell.title = day.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" }) +
        ": " + c + " solved";
      frag.appendChild(cell);
    }
    grid.replaceChildren(frag);
  }

  function render() {
    renderRows();
    renderPatterns();
    renderStats();
  }

  function changed() {
    writeLocal();
    render();
    writeFile();
  }

  // ---- actions -----------------------------------------------------------

  document.addEventListener("click", function (e) {
    var btn = e.target.closest && e.target.closest(".check.local");
    if (!btn) return;
    var id = btn.getAttribute("data-qid");
    if (!known.has(id)) return;
    if (solved[id]) delete solved[id];
    else solved[id] = dayString(new Date());
    changed();
  });

  function loadFrom(text, name) {
    var map = parseFile(text);
    if (!map) {
      setStatus(name + " isn't a progress file from this site, so nothing was loaded.");
      return false;
    }
    solved = map;
    writeLocal();
    render();
    var n = Object.keys(map).length;
    setStatus("Loaded " + n + (n === 1 ? " solved question" : " solved questions") + " from " + name + ".");
    return true;
  }

  var saveBtn = document.getElementById("pf-save");
  var openBtn = document.getElementById("pf-open");
  var input = document.getElementById("pf-input");
  var reconnectBtn = document.getElementById("pf-reconnect");

  if (saveBtn) saveBtn.addEventListener("click", async function () {
    if (!canPick) return download();
    try {
      fileHandle = await window.showSaveFilePicker({ suggestedName: FILE_NAME, types: fileTypes });
    } catch (e) {
      return; // picker closed
    }
    await rememberHandle(fileHandle);
    if (reconnectBtn) reconnectBtn.hidden = true;
    await writeFile();
  });

  if (openBtn) openBtn.addEventListener("click", async function () {
    if (!canPick) {
      if (input) input.click();
      return;
    }
    var picked;
    try {
      picked = (await window.showOpenFilePicker({ types: fileTypes }))[0];
    } catch (e) {
      return; // picker closed
    }
    var file, text;
    try {
      file = await picked.getFile();
      text = await file.text();
    } catch (e) {
      setStatus("Couldn't read " + picked.name + ".");
      return;
    }
    if (loadFrom(text, file.name)) {
      // Ask for write access now, while the click still counts, so later ticks save to the file.
      try {
        if ((await picked.requestPermission({ mode: "readwrite" })) === "granted") {
          fileHandle = picked;
          await rememberHandle(picked);
          if (reconnectBtn) reconnectBtn.hidden = true;
          var n = Object.keys(solved).length;
          setStatus("Loaded " + n + (n === 1 ? " solved question" : " solved questions") +
            " from " + file.name + ". New ticks save to it too.");
        } else {
          fileHandle = null;
        }
      } catch (e) {
        fileHandle = null;
      }
    }
  });

  // Older phone browsers lack Blob.text(), so fall back to FileReader.
  function readText(file) {
    if (typeof file.text === "function") return file.text();
    return new Promise(function (resolve, reject) {
      var r = new FileReader();
      r.onload = function () { resolve(String(r.result)); };
      r.onerror = function () { reject(r.error); };
      r.readAsText(file);
    });
  }

  if (input) input.addEventListener("change", async function () {
    var file = input.files && input.files[0];
    if (file) {
      try {
        loadFrom(await readText(file), file.name);
      } catch (e) {
        setStatus("Couldn't read " + file.name + ".");
      }
    }
    input.value = "";
  });

  // Chrome and Edge can reopen the last file, after one click to allow it.
  if (canPick && reconnectBtn) {
    storedHandle().then(function (h) {
      if (!h) return;
      reconnectBtn.textContent = "Reconnect " + h.name;
      reconnectBtn.hidden = false;
      reconnectBtn.addEventListener("click", async function () {
        try {
          if ((await h.requestPermission({ mode: "readwrite" })) !== "granted") return;
          var file = await h.getFile();
          var fromFile = parseFile(await file.text());
          if (!fromFile) {
            setStatus(h.name + " isn't a progress file from this site, so nothing was loaded.");
            return;
          }
          // Keep ticks made in this browser before reconnecting as well.
          Object.keys(solved).forEach(function (id) {
            if (!fromFile[id]) fromFile[id] = solved[id];
          });
          solved = fromFile;
          fileHandle = h;
          reconnectBtn.hidden = true;
          writeLocal();
          render();
          await writeFile();
        } catch (e) {
          await forgetHandle();
          reconnectBtn.hidden = true;
          setStatus(h.name + " wasn't found, so nothing was loaded from it. Your ticks in this browser are still here.");
        }
      });
    });
  }

  // Search results replace the question list, so mark the new rows too.
  document.body.addEventListener("htmx:afterSwap", render);

  if (!canPick) {
    setStatus("Ticks are kept in this browser. Press Save progress file to download a copy, and Open progress file to load one back.");
  }
  render();
})();
