(function () {
  "use strict";

  function clearNode(n) {
    while (n && n.firstChild) n.removeChild(n.firstChild);
  }

  function mk(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined && text !== null) e.textContent = String(text);
    return e;
  }

  function strOf(v) {
    if (v === undefined || v === null) return "";
    if (Array.isArray(v)) return v.filter(function (x) { return x !== null && x !== undefined; }).map(String).join(" ");
    return String(v);
  }

  function addClassToken(list, token) {
    if (!token) return list;
    if (list.indexOf(token) === -1) list.push(token);
    return list;
  }

  function parseTimeString(s) {
    var str = String(s === undefined || s === null ? "" : s).trim();
    var m = str.match(/^(?:(\d+)h)?\s*(?:(\d+)m)?\s*(?:(\d+(?:\.\d+)?)s)?\s*(?:(\d+(?:\.\d+)?)ms)?$/);
    if (!m) return 0;
    return (Number(m[1] || 0) * 3600000) +
      (Number(m[2] || 0) * 60000) +
      (Number(m[3] || 0) * 1000) +
      Number(m[4] || 0);
  }

  function jsFormatDuration(duration) {
    var ms = duration % 1000;
    var s = Math.floor((duration / 1000) % 60);
    var m = Math.floor((duration / 60000) % 60);
    var h = Math.floor(duration / 3600000);
    var formatted = "";
    if (h > 0) formatted += h + "h ";
    if (m > 0 || h > 0) formatted += m + "m ";
    if (s > 0 || m > 0 || h > 0) formatted += s + "s ";
    if (ms > 0 || formatted.length === 0) {
      if (Math.round(ms) !== ms) ms = ms.toFixed(2);
      formatted += ms + "ms";
    }
    return formatted.trim();
  }

  function sectionTitleOf(sec) {
    return (sec && sec.title) ? String(sec.title) : "";
  }

  window.BhTablesUI = {
    mount: function (ctx) {
      ctx = ctx || {};
      var bhData = ctx.bhData || {};
      var sysData = bhData.system || { realtime_text: "", sections: [], sidebar: [] };
      var histData = bhData.history || { count: 0, summaries: [] };
      var appData = bhData.app || { apps: [], sort_options: [], profiles: [] };
      var state = ctx.state || (ctx.state = {});
      var els = ctx.els || {};
      var sidebar = els.sidebar || document.getElementById("tl-sidebar");
      var tableWrap = null;
      var panelBody = els.tablePanel || document.getElementById("tl-table-panel");
      var rightTabsEl = els.rightTabsEl || document.getElementById("tl-right-tabs");
      var panelTables = null;
      var resizerEl = null;

      if (sidebar) {
        var sbParent = sidebar.parentNode;
        var sib = sidebar.nextElementSibling;
        while (sib && !tableWrap) {
          if (sib.id === "tl-table-wrap") tableWrap = sib;
          sib = sib.nextElementSibling;
        }
        if (!tableWrap) tableWrap = document.getElementById("tl-table-wrap") || sbParent;
      }

      state.bhUiActive = true;

      var uidCounter = 1;
      var nextDtId = function () {
        var n = uidCounter++;
        return "DataTables_Table_" + n;
      };

      var rtMs = parseTimeString(sysData.realtime_text || "0");
      var factor = rtMs > 0 ? (3600000 / rtMs) : 1;

      var normCache = typeof WeakMap !== "undefined" ? new WeakMap() : null;
      var normCacheList = [];

      function getNormalizedRows(t) {
        if (normCache && normCache.has(t)) return normCache.get(t);
        var nk = t.nk || [];
        var hasNorm = false;
        for (var k = 0; k < nk.length; k++) {
          if (Number(nk[k] || 0) !== 0) { hasNorm = true; break; }
        }
        var rows = t.rows || [];
        var out = rows.map(function (r, idx) {
          var rawCells = (r.c || []).map(function (c) { return c === undefined || c === null ? "" : String(c); });
          var cells = rawCells.slice();
          if (hasNorm) {
            for (var j = 0; j < nk.length && j < cells.length; j++) {
              var kind = Number(nk[j] || 0);
              if (kind === 1) {
                var v = parseInt(parseTimeString(cells[j]) * factor, 10);
                cells[j] = jsFormatDuration(v).replace(/\s+/g, "");
              } else if (kind === 2) {
                cells[j] = (Number(cells[j]) * factor).toFixed(2);
              } else if (kind === 3) {
                cells[j] = (parseFloat(cells[j]) * factor).toFixed(2);
              }
            }
          }
          return { r: r, cells: cells, origIndex: idx };
        });
        if (normCache) normCache.set(t, out);
        else normCacheList.push({ t: t, out: out });
        return out;
      }

      var sortOptions = appData.sort_options || [];
      var apps = appData.apps || [];
      var profiles = appData.profiles || [];
      var profileByUid = {};
      for (var pi = 0; pi < profiles.length; pi++) profileByUid[Number(profiles[pi].uid)] = profiles[pi];

      var appByUid = {};
      for (var ai = 0; ai < apps.length; ai++) appByUid[Number(apps[ai].uid)] = apps[ai];

      function initialSortKey() {
        var cand = state.appSort;
        if (cand && sortOptions.some(function (o) { return o.value === cand; })) return cand;
        return "name";
      }

      var sortKey = initialSortKey();
      var activePane = "system";
      var currentHistorySummary = 0;
      var showLowMetrics = false;
      var openSections = {};
      var tableStates = {};
      var sectionNodes = {};
      var liByGroup = { system: {}, history: {}, app: {} };
      var groupOpen = { system: true, history: false, app: false };
      var groupRefs = {};
      var currentSummaryWrapperEl = null;
      var lastCopyText = "";
      var selectedUid = (state.selectedUid !== undefined && state.selectedUid !== null) ? Number(state.selectedUid) : null;

      function openKey(pane, secId) {
        return pane + "::" + secId;
      }

      function getTableState(key, t) {
        var st = tableStates[key];
        if (!st) {
          st = {
            search: "",
            page: 0,
            pageSize: t.page_size || 5,
            sortCol: -1,
            sortDir: 0
          };
          tableStates[key] = st;
        }
        return st;
      }

      function isCollapsibleKind(kind) {
        return kind === "inline" || kind === "power-states";
      }

      function hcString(t, i) {
        return strOf(t.hc && t.hc[i]);
      }

      function isDurationCol(t, colIdx) {
        var classes = hcString(t, colIdx).split(/\s+/);
        return classes.indexOf("duration") !== -1;
      }

      function sortableValueCompare(a, b, t, colIdx) {
        if (isDurationCol(t, colIdx)) {
          var ta = parseTimeString(a);
          var tb = parseTimeString(b);
          return ta === tb ? 0 : (ta < tb ? -1 : 1);
        }
        var sa = String(a).replace(/,/g, "").trim();
        var sb = String(b).replace(/,/g, "").trim();
        var na = Number(sa);
        var nb = Number(sb);
        var bothNum = sa !== "" && sb !== "" && isFinite(na) && isFinite(nb);
        if (!bothNum) {
          var pctA = sa.replace(/%$/, "");
          var pctB = sb.replace(/%$/, "");
          var pa = Number(pctA);
          var pb = Number(pctB);
          if (pctA !== "" && pctB !== "" && sa.slice(-1) === "%" && sb.slice(-1) === "%" && isFinite(pa) && isFinite(pb)) {
            return pa === pb ? 0 : (pa < pb ? -1 : 1);
          }
        }
        if (bothNum) return na === nb ? 0 : (na < nb ? -1 : 1);
        var la = sa.toLowerCase();
        var lb = sb.toLowerCase();
        if (la === lb) return 0;
        return la < lb ? -1 : 1;
      }

      function getOrderedApps() {
        var indexed = apps.map(function (a, idx) { return { a: a, idx: idx }; });
        if (sortKey === "name") {
          indexed.sort(function (x, y) {
            var an = x.a.name || "", bn = y.a.name || "";
            return an === bn ? (x.idx - y.idx) : (an > bn ? 1 : -1);
          });
        } else {
          indexed.sort(function (x, y) {
            var xval = x.a.sort_vals ? x.a.sort_vals[sortKey] : undefined;
            var yval = y.a.sort_vals ? y.a.sort_vals[sortKey] : undefined;
            var cmp = 0;
            if (!xval && !yval) cmp = 0;
            else if (!yval) cmp = (typeof xval === "string") ? 1 : -1;
            else if (!xval) cmp = (typeof yval === "string") ? -1 : 1;
            else if (typeof xval === "string") cmp = xval === yval ? 0 : (xval > yval ? 1 : -1);
            else cmp = yval - xval;
            return cmp || (x.idx - y.idx);
          });
        }
        return indexed.map(function (it) { return it.a; });
      }

      function buildCopyText(table, sectionTitle) {
        var trs = table.querySelectorAll("tr");
        var grid = [];
        var maxLens = [];
        for (var i = 0; i < trs.length; i++) {
          var cells = trs[i].querySelectorAll("th, td");
          var rowArr = [];
          for (var j = 0; j < cells.length; j++) {
            var txt = (cells[j].textContent || "").replace(/^\s+|\s+$/g, "");
            rowArr.push(txt);
            var len = txt.length;
            if (maxLens[j] === undefined || len > maxLens[j]) maxLens[j] = len;
          }
          grid.push(rowArr);
        }
        var lines = [];
        for (var r = 0; r < grid.length; r++) {
          var row = grid[r];
          var numEmpty = 0;
          var padded = [];
          for (var c = 0; c < row.length; c++) {
            if (row[c].length === 0) numEmpty++;
            var pad = "";
            var need = (maxLens[c] || 0) - row[c].length;
            for (var p = 0; p < need; p++) pad += " ";
            padded.push(row[c] + pad);
          }
          if (numEmpty !== row.length && row.length > 0) lines.push(padded.join(" | "));
        }
        var head = sectionTitle ? (sectionTitle + "\n") : "";
        return head + (lines.length ? (lines.join("\n") + "\n") : "");
      }

      function doCopy(text) {
        lastCopyText = text;
        try {
          if (typeof navigator !== "undefined" && navigator.clipboard && navigator.clipboard.writeText) {
            var ret = navigator.clipboard.writeText(text);
            if (ret && typeof ret.catch === "function") ret.catch(function () {});
          }
        } catch (e0) {}
        try {
          var ta = document.createElement("textarea");
          ta.value = text;
          ta.style.position = "fixed";
          ta.style.left = "-9999px";
          document.body.appendChild(ta);
          ta.select();
          document.execCommand("copy");
          document.body.removeChild(ta);
        } catch (e1) {}
      }

      function pageNumberItems(page, pages) {
        var out = [];
        var k;
        if (pages <= 7) {
          for (k = 0; k < pages; k++) out.push(k);
          return out;
        }
        if (page <= 3) {
          for (k = 0; k < 5; k++) out.push(k);
          out.push("ellipsis");
          out.push(pages - 1);
        } else if (page >= pages - 4) {
          out.push(0);
          out.push("ellipsis");
          for (k = pages - 5; k < pages; k++) out.push(k);
        } else {
          out.push(0);
          out.push("ellipsis");
          out.push(page - 1);
          out.push(page);
          out.push(page + 1);
          out.push("ellipsis");
          out.push(pages - 1);
        }
        return out;
      }

      function buildDataTable(t, tableKey, sectionTitle, getSectionBodyEl) {
        var st = getTableState(tableKey, t);
        var normRows = getNormalizedRows(t);
        var wrapper = mk("div", "dataTables_wrapper no-footer bh-dt-wrapper");

        var copyBtn = mk("button", "btn btn-default btn-xs table-copy", "Copy");
        copyBtn.type = "button";
        copyBtn.addEventListener("click", function (ev) {
          ev.preventDefault();
          doCopy(buildCopyText(tableEl, sectionTitle));
        });
        wrapper.appendChild(copyBtn);

        var lengthEl = null;
        if (!t.no_paging) {
          lengthEl = mk("div", "dataTables_length");
          var lbl = mk("label");
          lbl.appendChild(document.createTextNode("Show "));
          var sel = document.createElement("select");
          var lens = [5, 10, 25, 50, -1];
          var labels = ["5", "10", "25", "50", "All"];
          for (var li = 0; li < lens.length; li++) {
            var op = mk("option", "", labels[li]);
            op.value = String(lens[li]);
            sel.appendChild(op);
          }
          sel.value = String(st.pageSize);
          sel.addEventListener("change", function () {
            st.pageSize = Number(sel.value);
            st.page = 0;
            updateTableBody();
          });
          lbl.appendChild(sel);
          lbl.appendChild(document.createTextNode(" entries"));
          lengthEl.appendChild(lbl);
          wrapper.appendChild(lengthEl);
        }

        var filterInput = null;
        if (!t.no_searching) {
          var filterEl = mk("div", "dataTables_filter");
          var flbl = mk("label");
          flbl.appendChild(document.createTextNode("Search:"));
          filterInput = mk("input");
          filterInput.type = "search";
          filterInput.value = st.search || "";
          var onFilter = function () {
            st.search = filterInput.value;
            st.page = 0;
            updateTableBody();
          };
          filterInput.addEventListener("input", onFilter);
          filterInput.addEventListener("keyup", onFilter);
          flbl.appendChild(filterInput);
          filterEl.appendChild(flbl);
          wrapper.appendChild(filterEl);
        }

        var tableEl = document.createElement("table");
        var clsList = [];
        var tClasses = Array.isArray(t.classes) ? t.classes : strOf(t.classes).split(/\s+/);
        tClasses.forEach(function (c) { if (c) addClassToken(clsList, c); });
        addClassToken(clsList, "display");
        addClassToken(clsList, "dataTable");
        addClassToken(clsList, "no-footer");
        tableEl.className = clsList.join(" ");
        tableEl.setAttribute("role", "grid");
        var tableId = t.id || nextDtId();
        tableEl.setAttribute("id", tableId);
        tableEl.id = tableId;

        var colWidths = t.cw || [];
        if (colWidths.length > 0) {
          var cg = document.createElement("colgroup");
          for (var ci = 0; ci < colWidths.length; ci++) {
            var col = document.createElement("col");
            col.setAttribute("span", "1");
            if (colWidths[ci]) {
              col.setAttribute("width", String(colWidths[ci]));
              col.style.width = String(colWidths[ci]);
            }
            cg.appendChild(col);
          }
          tableEl.appendChild(cg);
        }

        var thEls = [];
        var headers = t.headers || [];
        if (!t.no_header && headers.length > 0) {
          var thead = document.createElement("thead");
          var htr = document.createElement("tr");
          for (var hi = 0; hi < headers.length; hi++) {
            var tagName = strOf(t.ht && t.ht[hi]);
            var th = document.createElement(tagName === "td" ? "td" : "th");
            th.textContent = headers[hi] === undefined || headers[hi] === null ? "" : String(headers[hi]);
            var htitle = t.hti ? t.hti[hi] : null;
            if (htitle) th.setAttribute("title", String(htitle));
            if (!t.no_ordering) {
              (function (colIdx) {
                th.addEventListener("click", function () {
                  if (st.sortCol !== colIdx) {
                    st.sortCol = colIdx;
                    st.sortDir = 1;
                  } else if (st.sortDir === 1) {
                    st.sortDir = -1;
                  } else {
                    st.sortCol = -1;
                    st.sortDir = 0;
                  }
                  st.page = 0;
                  updateTableBody();
                });
              })(hi);
            }
            thEls.push(th);
            htr.appendChild(th);
          }
          thead.appendChild(htr);
          tableEl.appendChild(thead);
        }

        var tbody = document.createElement("tbody");
        tableEl.appendChild(tbody);
        wrapper.appendChild(tableEl);

        var infoEl = null;
        var paginateEl = null;
        if (!t.no_paging) {
          if (!t.no_info) {
            infoEl = mk("div", "dataTables_info");
            infoEl.setAttribute("role", "status");
            infoEl.setAttribute("aria-live", "polite");
            wrapper.appendChild(infoEl);
          }
          paginateEl = mk("div", "dataTables_paginate paging_simple_numbers");
          wrapper.appendChild(paginateEl);
        }

        function updateThClasses() {
          for (var i = 0; i < thEls.length; i++) {
            var base = hcString(t, i);
            var sortCls = "sorting";
            if (t.no_ordering) sortCls = "sorting_disabled";
            else if (st.sortCol === i && st.sortDir === 1) sortCls = "sorting_asc";
            else if (st.sortCol === i && st.sortDir === -1) sortCls = "sorting_desc";
            thEls[i].className = base ? (base + " " + sortCls) : sortCls;
          }
        }

        function buildHistButton(rowEntry, colIdx) {
          var btn = mk("button", "btn btn-default show-histogram");
          btn.type = "button";
          var sp = mk("span", "bh-hist-icon");
          btn.appendChild(sp);
          btn.addEventListener("click", function (ev) {
            ev.preventDefault();
            ev.stopPropagation();
            showWakeHistogram(t, rowEntry.r, rowEntry.cells, wrapper, getSectionBodyEl ? getSectionBodyEl() : wrapper);
          });
          return btn;
        }

        function updateTableBody() {
          updateThClasses();
          var filtered = [];
          var terms = (st.search || "").toLowerCase().split(/\s+/).filter(function (x) { return x.length > 0; });
          for (var i = 0; i < normRows.length; i++) {
            var entry = normRows[i];
            if (terms.length > 0) {
              var line = entry.cells.join(" ").toLowerCase();
              var ok = true;
              for (var k = 0; k < terms.length; k++) {
                if (line.indexOf(terms[k]) === -1) { ok = false; break; }
              }
              if (!ok) continue;
            }
            filtered.push(entry);
          }
          if (!t.no_ordering && st.sortCol >= 0 && st.sortDir !== 0) {
            var col = st.sortCol;
            var dir = st.sortDir;
            filtered.sort(function (a, b) {
              var ca = sortableValueCompare(a.cells[col] || "", b.cells[col] || "", t, col) * dir;
              return ca || (a.origIndex - b.origIndex);
            });
          }

          var slice;
          var totalFiltered = filtered.length;
          if (t.no_paging || t.hide_zero_col1) {
            slice = filtered;
          } else {
            var pageLen = st.pageSize < 0 ? Math.max(1, totalFiltered) : Math.max(1, st.pageSize);
            var totalPages = Math.max(1, Math.ceil(totalFiltered / pageLen));
            if (st.page >= totalPages) st.page = totalPages - 1;
            if (st.page < 0) st.page = 0;
            slice = filtered.slice(st.page * pageLen, (st.page + 1) * pageLen);
          }

          clearNode(tbody);
          var histSet = null;
          for (var r = 0; r < slice.length; r++) {
            var item = slice[r];
            var rowObj = item.r;
            var tr = document.createElement("tr");
            var rcls = [];
            addClassToken(rcls, r % 2 === 0 ? "odd" : "even");
            var rawRc = rowObj.cls;
            if (Array.isArray(rawRc)) {
              rawRc.forEach(function (c) { addClassToken(rcls, String(c)); });
            } else {
              strOf(rawRc).split(/\s+/).forEach(function (c) { if (c) addClassToken(rcls, c); });
            }
            if (rowObj.j) {
              addClassToken(rcls, "row-clickable");
              addClassToken(rcls, "table-jump");
              tr.setAttribute("data-jump", String(rowObj.j));
            }
            tr.className = rcls.join(" ");

            var isZeroRow = false;
            if (t.hide_zero_col1) {
              var valText = item.cells.length > 1 ? String(item.cells[1]) : "";
              isZeroRow = !/[1-9]/.test(valText);
              if (isZeroRow) {
                addClassToken(rcls, "label-zero-value-row");
                tr.className = rcls.join(" ");
                tr.style.display = showLowMetrics ? "" : "none";
              } else {
                tr.style.display = "";
              }
            }

            for (var j = 0; j < item.cells.length; j++) {
              var td = document.createElement("td");
              var titles = rowObj.t;
              if (titles && titles[j]) td.setAttribute("title", String(titles[j]));
              var hasHist = rowObj.hb && rowObj.hb.indexOf(j) !== -1;
              if (hasHist) {
                td.appendChild(buildHistButton(item, j));
              } else {
                td.textContent = item.cells[j];
              }
              tr.appendChild(td);
            }
            if (rowObj.j) {
              (function (jumpStr) {
                tr.addEventListener("click", function (ev) {
                  ev.preventDefault();
                  var targetId = jumpStr.charAt(0) === "#" ? jumpStr.slice(1) : jumpStr;
                  jumpToSection("system", targetId, true);
                });
              })(String(rowObj.j));
            }
            tbody.appendChild(tr);
          }

          if (infoEl) {
            var infoText;
            if (totalFiltered === 0) {
              infoText = "Showing 0 to 0 of 0 entries";
            } else if (t.no_paging || t.hide_zero_col1 || st.pageSize < 0) {
              infoText = "Showing 1 to " + totalFiltered + " of " + totalFiltered + " entries";
            } else {
              var pl = Math.max(1, st.pageSize);
              infoText = "Showing " + (st.page * pl + 1) + " to " + Math.min(totalFiltered, (st.page + 1) * pl) + " of " + totalFiltered + " entries";
            }
            if (st.search && totalFiltered < normRows.length) {
              infoText += " (filtered from " + normRows.length + " total entries)";
            }
            infoEl.textContent = infoText;
          }

          if (paginateEl) {
            clearNode(paginateEl);
            var plen = st.pageSize < 0 ? Math.max(1, totalFiltered) : Math.max(1, st.pageSize);
            var pages = Math.max(1, Math.ceil(totalFiltered / plen));
            var cur = st.page;
            var dtIdx = 0;
            var makeBtn = function (label, cls, targetPage) {
              var a = mk("a", "paginate_button " + cls, label);
              a.setAttribute("aria-controls", tableId);
              a.setAttribute("data-dt-idx", String(dtIdx++));
              a.setAttribute("tabindex", "0");
              if (cls.indexOf("disabled") === -1) {
                a.addEventListener("click", function (ev) {
                  ev.preventDefault();
                  if (st.page === targetPage) return;
                  st.page = targetPage;
                  updateTableBody();
                });
              } else {
                a.addEventListener("click", function (ev) { ev.preventDefault(); });
              }
              return a;
            };
            paginateEl.appendChild(makeBtn("Previous", cur > 0 ? "previous" : "previous disabled", cur - 1));
            var items = pageNumberItems(cur, pages);
            for (var p = 0; p < items.length; p++) {
              if (items[p] === "ellipsis") {
                paginateEl.appendChild(mk("span", "ellipsis", "\u2026"));
              } else {
                var pn = items[p];
                paginateEl.appendChild(makeBtn(String(pn + 1), pn === cur ? "current" : "", pn));
              }
            }
            paginateEl.appendChild(makeBtn("Next", cur < pages - 1 ? "next" : "next disabled", cur + 1));
          }
        }

        updateTableBody();
        return { root: wrapper, table: tableEl, update: updateTableBody };
      }

      function toggleClass(el, cls, on) {
        if (!el) return;
        if (on) {
          if ((" " + el.className + " ").indexOf(" " + cls + " ") === -1) {
            el.className = (el.className ? (el.className + " ") : "") + cls;
          }
        } else {
          var parts = el.className ? el.className.split(/\s+/) : [];
          var kept = [];
          for (var i = 0; i < parts.length; i++) if (parts[i] && parts[i] !== cls) kept.push(parts[i]);
          el.className = kept.join(" ");
        }
      }

      function pad2(n) {
        return n < 10 ? "0" + n : String(n);
      }

      function fmtClock(ms) {
        try {
          if (ctx.BHTL && typeof ctx.BHTL.formatTzClock === "function") {
            var tzName = (ctx.data && ctx.data.report_timezone) ? ctx.data.report_timezone : "UTC";
            return ctx.BHTL.formatTzClock(ms, { mode: "iana", name: tzName }, false);
          }
        } catch (e) {}
        var rem = ((ms % 86400000) + 86400000) % 86400000;
        return pad2(Math.floor(rem / 3600000)) + ":" + pad2(Math.floor((rem % 3600000) / 60000));
      }

      function showWakeHistogram(t, rowObj, cells, wrapper, sectionBody) {
        if (!sectionBody || !sectionBody.querySelector) return;
        var box = sectionBody.querySelector(".wakeups-histogram");
        if (!box) {
          box = mk("div", "wakeups-histogram");
          box.style.display = "none";
          var h4 = mk("h4", "title");
          var plot = mk("div", "plot");
          box.appendChild(h4);
          box.appendChild(plot);
          sectionBody.appendChild(box);
        }

        var isCheckin = (t.id === "kernel-wakeup-reasons") || (tableIdIs(wrapper, "kernel-wakeup-reasons"));
        var rawSecond = (cells && cells.length > 1) ? String(cells[1]) : "";
        var candidates = [];
        if (isCheckin) {
          var tt = (rowObj.t && rowObj.t[1]) ? String(rowObj.t[1]) : "";
          if (tt) candidates.push(tt.trim());
          if (rawSecond.trim()) candidates.push(rawSecond.trim());
        } else {
          var trimmed = rawSecond.trim();
          if (trimmed.length >= 2) candidates.push(trimmed.slice(1, -1).trim());
          candidates.push(trimmed);
        }

        var lanes = (ctx.data && Array.isArray(ctx.data.lanes)) ? ctx.data.lanes : [];
        function laneLabel(l) {
          return String(l.label || "") + " " + String(l.id || "");
        }
        function isWakeupLane(l) {
          var s = laneLabel(l).toLowerCase();
          return s.indexOf("wakeup") !== -1 || s.indexOf("wake") !== -1 || s.indexOf("cpu running") !== -1 || l.id === "cpu_running";
        }

        var times = [];
        var originMs = null;
        for (var ci = 0; ci < candidates.length && times.length === 0; ci++) {
          var reason = candidates[ci];
          if (!reason) continue;
          for (var li = 0; li < lanes.length; li++) {
            var lane = lanes[li];
            if (!isWakeupLane(lane)) continue;
            var items = lane.items || [];
            for (var ii = 0; ii < items.length; ii++) {
              var it = items[ii];
              if (it && Array.isArray(it.services)) {
                for (var si = 0; si < it.services.length; si++) {
                  var sv = it.services[si];
                  if (sv && String(sv.value).replace(/^\s+|\s+$/g, "") === reason) {
                    var et = Number(sv.endTime || sv.end_time || sv.s);
                    if (isFinite(et) && et > 0) times.push(et);
                  }
                }
              } else if (it) {
                var lbl = String(it.label === undefined ? (it.v || "") : it.label);
                if (lbl && lbl.indexOf(reason) !== -1) {
                  var ts = Number(it.s);
                  if (isFinite(ts) && ts > 0) times.push(ts);
                }
              }
            }
          }
        }

        if (times.length === 0) {
          for (var li2 = 0; li2 < lanes.length; li2++) {
            var cl = lanes[li2];
            if (cl.id === "cpu_running" || String(cl.label) === "CPU running") {
              var citems = cl.items || [];
              for (var ci2 = 0; ci2 < citems.length; ci2++) {
                var st = Number(citems[ci2] && citems[ci2].s);
                if (isFinite(st) && st > 100000000000) times.push(st);
              }
            }
          }
        }

        if (times.length === 0) {
          box.style.display = "none";
          return;
        }

        times.sort(function (a, b) { return a - b; });
        var BUCKET = 900000;
        var minT = times[0];
        var maxT = times[times.length - 1];
        var origin = Math.floor(minT / BUCKET) * BUCKET;
        var nBuckets = Math.floor((maxT - origin) / BUCKET) + 1;
        if (nBuckets < 1) nBuckets = 1;
        if (nBuckets > 400) nBuckets = 400;
        var counts = [];
        for (var bi = 0; bi < nBuckets; bi++) counts.push(0);
        for (var ti = 0; ti < times.length; ti++) {
          var bidx = Math.floor((times[ti] - origin) / BUCKET);
          if (bidx >= 0 && bidx < nBuckets) counts[bidx]++;
        }
        var maxC = 1;
        for (var bi2 = 0; bi2 < counts.length; bi2++) if (counts[bi2] > maxC) maxC = counts[bi2];

        var W = 950, H = 300, L = 48, R = 42, T = 12, B = 32;
        var PW = W - L - R, PH = H - T - B;
        var mkSvg = ctx.mkSvg;
        if (typeof mkSvg !== "function") {
          box.style.display = "none";
          return;
        }

        var svg = mkSvg("svg", { width: W, height: H, viewBox: "0 0 " + W + " " + H });
        var i, line, txt;

        var ticksY = [0, Math.round(maxC / 2), maxC];
        for (i = 0; i < ticksY.length; i++) {
          var yv = ticksY[i];
          var yy = T + PH - (yv / maxC) * PH;
          line = mkSvg("line", { x1: L, y1: yy, x2: L + PW, y2: yy, stroke: i === 0 ? "#333" : "#eee", "stroke-width": 1 });
          svg.appendChild(line);
          txt = mkSvg("text", { x: L - 6, y: yy + 4, "text-anchor": "end", "font-size": 10, fill: "#333" });
          txt.textContent = String(yv);
          svg.appendChild(txt);
        }

        var bw = Math.max(1, (PW / nBuckets) - 0.6);
        for (i = 0; i < nBuckets; i++) {
          if (counts[i] <= 0) continue;
          var bh = (counts[i] / maxC) * PH;
          var bx = L + (i / nBuckets) * PW;
          svg.appendChild(mkSvg("rect", { x: bx, y: T + PH - bh, width: bw, height: bh, fill: "#337ab7" }));
        }

        var battLane = null;
        for (i = 0; i < lanes.length; i++) {
          if (lanes[i].id === "batt_level" || String(lanes[i].label) === "Battery Level") {
            battLane = lanes[i];
            break;
          }
        }
        if (battLane) {
          var pts = [];
          var bitems = battLane.items || [];
          var endX = origin + nBuckets * BUCKET;
          for (i = 0; i < bitems.length; i++) {
            var bs = Number(bitems[i] && bitems[i].s);
            var bv = Number(bitems[i] && bitems[i].v);
            if (isFinite(bs) && isFinite(bv) && bs >= origin && bs <= endX) {
              var px = L + ((bs - origin) / (nBuckets * BUCKET)) * PW;
              var py = T + PH - (Math.max(0, Math.min(100, bv)) / 100) * PH;
              pts.push(px.toFixed(1) + "," + py.toFixed(1));
            }
          }
          if (pts.length > 1) {
            svg.appendChild(mkSvg("polyline", { points: pts.join(" "), fill: "none", stroke: "#d62728", "stroke-width": 1.5 }));
          }
          var rt = [0, 50, 100];
          for (i = 0; i < rt.length; i++) {
            var ry = T + PH - (rt[i] / 100) * PH;
            txt = mkSvg("text", { x: L + PW + 5, y: ry + 4, "font-size": 10, fill: "#d62728" });
            txt.textContent = String(rt[i]);
            svg.appendChild(txt);
          }
        }

        for (i = 0; i <= 5; i++) {
          var tm = origin + (nBuckets * BUCKET * i) / 5;
          var tx = L + (PW * i) / 5;
          txt = mkSvg("text", { x: tx, y: H - 10, "text-anchor": i === 0 ? "start" : (i === 5 ? "end" : "middle"), "font-size": 10, fill: "#333" });
          txt.textContent = fmtClock(tm);
          svg.appendChild(txt);
        }

        var plotEl = box.querySelector(".plot");
        clearNode(plotEl);
        plotEl.appendChild(svg);
        box.querySelector(".title").textContent = candidates[0] || candidates[candidates.length - 1] || rawSecond;
        box.style.display = "block";
      }

      function tableIdIs(wrapper, id) {
        var t = wrapper && wrapper.querySelector ? wrapper.querySelector("table") : null;
        return !!(t && (t.id === id || t.getAttribute("id") === id));
      }

      function renderTableInto(sec, t, pane, tableIdx, parentEl, sectionBody) {
        var host = parentEl;
        var hostDiv = null;
        if (t.cid) {
          var cdiv = mk("div");
          cdiv.id = t.cid;
          cdiv.setAttribute("id", t.cid);
          cdiv.style.display = t.initially_hidden ? "none" : "block";
          parentEl.appendChild(cdiv);
          host = cdiv;
          hostDiv = cdiv;
        }
        var key = pane + "|" + sec.id + "|t" + tableIdx + "|" + (t.id || "");
        var built = buildDataTable(t, key, sectionTitleOf(sec), function () { return sectionBody; });
        host.appendChild(built.root);
        return { built: built, hostDiv: hostDiv };
      }

      function renderSectionBodyContent(sec, bodyEl, pane) {
        var blocks = sec.blocks || [];
        var tables = sec.tables || [];
        var i, b, built;

        var hasZeroTable = sec.id === "aggregated-checkin" || tables.some(function (t) { return t.hide_zero_col1; }) || blocks.some(function (b) { return b.table && b.table.hide_zero_col1; });
        if (hasZeroTable) {
          var zInput = document.createElement("input");
          zInput.type = "checkbox";
          zInput.id = "show-low-metrics";
          zInput.setAttribute("id", "show-low-metrics");
          zInput.checked = !!showLowMetrics;
          var zLbl = mk("label");
          zLbl.setAttribute("for", "show-low-metrics");
          zLbl.style.fontWeight = "normal";
          zLbl.style.display = "inline";
          zLbl.style.marginBottom = "0";
          zLbl.appendChild(document.createTextNode("Show metrics with 0 values."));
          zLbl.appendChild(document.createElement("br"));
          bodyEl.appendChild(zInput);
          bodyEl.appendChild(zLbl);
          zInput.addEventListener("change", function () {
            showLowMetrics = zInput.checked;
            var rows = bodyEl.querySelectorAll("tbody tr.label-zero-value-row");
            for (var zi = 0; zi < rows.length; zi++) rows[zi].style.display = showLowMetrics ? "" : "none";
          });
        }

        if (blocks.length > 0) {
          for (i = 0; i < blocks.length; i++) {
            b = blocks[i];
            if (b.heading) {
              if (sec.kind !== "power-states") bodyEl.appendChild(document.createElement("br"));
              bodyEl.appendChild(mk("h4", "", b.heading));
            }
            if (b.table) {
              built = renderTableInto(sec, b.table, pane, i, bodyEl, bodyEl);
            } else if (b.text) {
              bodyEl.appendChild(mk("p", "", b.text));
            }
          }
          return;
        }

        var isWakeupPair = tables.length === 2 && (
          (tables[0].cid === "wakeup-breakdown" && tables[1].cid === "wakeup-no-breakdown") ||
          sec.id === "wakeups" || sec.official_id === "wakeups"
        );
        if (isWakeupPair) {
          var topWrap = mk("div");
          var cb = document.createElement("input");
          cb.type = "checkbox";
          cb.id = "show-wakeup-breakdown";
          cb.setAttribute("id", "show-wakeup-breakdown");
          var wlbl = mk("label", "", "Break down wakeup alarms by alarm name");
          wlbl.setAttribute("for", "show-wakeup-breakdown");
          wlbl.style.fontWeight = "normal";
          topWrap.appendChild(cb);
          topWrap.appendChild(document.createTextNode(" "));
          topWrap.appendChild(wlbl);
          topWrap.appendChild(document.createElement("br"));
          bodyEl.appendChild(topWrap);

          var r0 = renderTableInto(sec, tables[0], pane, 0, bodyEl, bodyEl);
          var r1 = renderTableInto(sec, tables[1], pane, 1, bodyEl, bodyEl);
          var b0 = r0.built, b1 = r1.built;
          var d0 = r0.hostDiv;
          var d1 = r1.hostDiv;
          if (!d0) {
            d0 = mk("div"); d0.id = "wakeup-breakdown"; d0.setAttribute("id", "wakeup-breakdown");
            bodyEl.insertBefore(d0, b0.root); d0.appendChild(b0.root);
          }
          if (!d1) {
            d1 = mk("div"); d1.id = "wakeup-no-breakdown"; d1.setAttribute("id", "wakeup-no-breakdown");
            bodyEl.insertBefore(d1, b1.root); d1.appendChild(b1.root);
          }
          var setPair = function (checked) {
            d0.style.display = checked ? "block" : "none";
            d1.style.display = checked ? "none" : "block";
          };
          setPair(false);
          cb.checked = false;
          cb.addEventListener("change", function () { setPair(cb.checked); });
          return;
        }

        for (i = 0; i < tables.length; i++) {
          renderTableInto(sec, tables[i], pane, i, bodyEl, bodyEl);
        }
      }

      function applyEntryVisual(entry) {
        var open = entry.open;
        if (entry.iconEl) entry.iconEl.textContent = open ? "\u2212" : "+";
        if (entry.body && entry.collapsible) entry.body.style.display = open ? "block" : "none";
        if (entry.heading) toggleClass(entry.heading, "summary-title-highlight", !!(open && entry.collapsible));
        var li = entry.liEl || (liByGroup[entry.pane] && liByGroup[entry.pane][entry.secId]);
        if (li) toggleClass(li, "list-item-active", !!(open && entry.collapsible));
      }

      function setSectionOpen(sectionId, open) {
        var entry = sectionNodes[sectionId];
        if (!entry || !entry.collapsible) return;
        entry.open = !!open;
        openSections[entry.key] = entry.open;
        applyEntryVisual(entry);
      }

      function toggleSection(sectionId) {
        var entry = sectionNodes[sectionId];
        if (!entry || !entry.collapsible) return;
        setSectionOpen(sectionId, !entry.open);
      }

      function renderSection(sec, pane, container) {
        var key = openKey(pane, sec.id);
        var domId = sec.official_id || sec.id;
        if (!sec.title && sec.kind !== "sorted-apps") {
          var bare = mk("div");
          bare.id = domId;
          bare.setAttribute("id", domId);
          container.appendChild(bare);
          renderSectionBodyContent(sec, bare, pane);
          sectionNodes[sec.id] = { secId: sec.id, key: key, pane: pane, sec: sec, heading: null, body: bare, target: bare, iconEl: null, collapsible: false, open: true };
          return bare;
        }
        if (sec.kind === "summary") {
          var h = mk("div", "summary-title");
          h.id = domId;
          h.setAttribute("id", domId);
          h.appendChild(mk("span", "", sec.title));
          var body = mk("div");
          container.appendChild(h);
          container.appendChild(body);
          renderSectionBodyContent(sec, body, pane);
          sectionNodes[sec.id] = { secId: sec.id, key: key, pane: pane, sec: sec, heading: h, body: body, target: h, iconEl: null, collapsible: false, open: true };
          return h;
        }
        var ih = mk("div", "summary-title-inline");
        ih.id = domId;
        ih.setAttribute("id", domId);
        var icon = mk("span", "show-hide-inline", "+");
        ih.appendChild(icon);
        ih.appendChild(mk("span", "", sec.title));
        var ibody = mk("div", "summary-content sliding");
        container.appendChild(ih);
        container.appendChild(ibody);
        var initialOpen = openSections[key] !== undefined ? !!openSections[key] : !!sec.default_expanded;
        var entry = { secId: sec.id, key: key, pane: pane, sec: sec, heading: ih, body: ibody, target: ih, iconEl: icon, collapsible: isCollapsibleKind(sec.kind) || sec.kind === "sorted-apps", open: initialOpen };
        sectionNodes[sec.id] = entry;
        renderSectionBodyContent(sec, ibody, pane);
        applyEntryVisual(entry);
        if (sec.initially_hidden) {
          ih.style.display = "none";
          ibody.style.display = "none";
        }
        ih.addEventListener("click", function (ev) {
          if (ev.target && ev.target.className === "bh-hist-btn") return;
          toggleSection(sec.id);
        });
        return ih;
      }

      var historySelEl = null;
      var historyUls = [];
      var historyLiMaps = [];
      var sysSidebarOrigText = {};

      function makeLi(itemText, secId, onClick, visible) {
        var li = mk("li", "list-group-item", itemText);
        li.setAttribute("role", "button");
        if (secId) li.setAttribute("data-bh-section-id", secId);
        if (visible === false) li.style.display = "none";
        if (onClick) li.addEventListener("click", onClick);
        return li;
      }

      function buildSystemSidebarList(inner) {
        clearNode(inner);
        liByGroup.system = {};
        sysSidebarOrigText = {};
        var ul = mk("ul", "list-group");
        var items = sysData.sidebar || [];
        for (var i = 0; i < items.length; i++) {
          (function (item) {
            sysSidebarOrigText[item.section_id] = item.text;
            var li = makeLi(item.text, item.section_id, function (ev) {
              ev.preventDefault();
              jumpToSection("system", item.section_id, undefined);
            }, item.visible !== false);
            li.id = "toc-" + item.section_id;
            li.setAttribute("id", "toc-" + item.section_id);
            liByGroup.system[item.section_id] = li;
            ul.appendChild(li);
          })(items[i]);
        }
        inner.appendChild(ul);
      }

      function syncHistoryGroupVisibility() {
        for (var i = 0; i < historyUls.length; i++) {
          historyUls[i].style.display = (i === currentHistorySummary) ? "block" : "none";
        }
        liByGroup.history = historyLiMaps[currentHistorySummary] || {};
      }

      function buildHistorySidebarContent(inner) {
        clearNode(inner);
        historyUls = [];
        historyLiMaps = [];
        var sums = histData.summaries || [];
        var wrap = mk("div");
        wrap.style.padding = "5px";
        historySelEl = document.createElement("select");
        historySelEl.className = "bh-history-select";
        historySelEl.style.width = "100%";
        for (var i = 0; i < sums.length; i++) {
          var ov = sums[i].overview || {};
          var opt = mk("option", "", ov.option_text || ("Summary " + i));
          opt.value = String(i);
          historySelEl.appendChild(opt);
        }
        historySelEl.value = String(currentHistorySummary);
        historySelEl.addEventListener("change", function () {
          showHistorySummary(Number(historySelEl.value));
        });
        wrap.appendChild(historySelEl);
        inner.appendChild(wrap);

        for (var si = 0; si < sums.length; si++) {
          (function (s, idx) {
            var ul = mk("ul", "list-group summary-group");
            ul.id = "bh-hg-" + idx;
            ul.setAttribute("id", "bh-hg-" + idx);
            ul.style.display = (idx === currentHistorySummary) ? "block" : "none";
            var map = {};
            var items = s.sidebar || [];
            for (var j = 0; j < items.length; j++) {
              (function (item) {
                var li = makeLi(item.text, item.section_id, function (ev) {
                  ev.preventDefault();
                  jumpToSection("history", item.section_id, undefined);
                }, item.visible !== false);
                map[item.section_id] = li;
                ul.appendChild(li);
              })(items[j]);
            }
            historyUls.push(ul);
            historyLiMaps.push(map);
            inner.appendChild(ul);
          })(sums[si], si);
        }
        liByGroup.history = historyLiMaps[currentHistorySummary] || {};
      }

      function getCurrentProfile() {
        if (selectedUid === null || selectedUid === undefined) return null;
        return profileByUid[Number(selectedUid)] || null;
      }

      function buildAppSidebarContent(inner) {
        clearNode(inner);
        liByGroup.app = {};
        var profile = getCurrentProfile();
        if (!profile) {
          var na = mk("div", "noAppSelected");
          na.style.padding = "10px";
          na.appendChild(mk("span", "", "Please choose an application."));
          inner.appendChild(na);
          return;
        }
        var items = profile.sidebar || [];
        if (!items.length) {
          items = [];
          (profile.sections || []).forEach(function (sec) {
            var text = sec.title ? sec.title.replace(/:+\s*$/, "") : (sec.id === "miscSummary" ? "Misc Summary" : sec.id);
            items.push({ section_id: sec.id, text: text, visible: true });
          });
        }
        var ul = mk("ul", "list-group");
        for (var i = 0; i < items.length; i++) {
          (function (item) {
            var li = makeLi(item.text, item.section_id, function (ev) {
              ev.preventDefault();
              jumpToSection("app", item.section_id, undefined);
            }, item.visible !== false);
            liByGroup.app[item.section_id] = li;
            ul.appendChild(li);
          })(items[i]);
        }
        inner.appendChild(ul);
      }

      function syncGroupUi(key) {
        var ref = groupRefs[key];
        if (!ref) return;
        var open = !!groupOpen[key];
        ref.tri.textContent = open ? "\u25be" : "\u25b8";
        ref.bodyWrap.style.display = open ? "block" : "none";
        ref.bodyWrap.className = open ? "panel-collapse collapse in" : "panel-collapse collapse";
      }

      function syncAllGroupUi() {
        for (var k in groupOpen) if (Object.prototype.hasOwnProperty.call(groupOpen, k)) syncGroupUi(k);
      }

      function onGroupHeaderClick(key) {
        var willOpen = !groupOpen[key];
        if (willOpen) {
          for (var k in groupOpen) if (Object.prototype.hasOwnProperty.call(groupOpen, k)) groupOpen[k] = false;
          groupOpen[key] = true;
        } else {
          groupOpen[key] = false;
        }
        syncAllGroupUi();
        switchPane(key, true);
      }

      function buildAccordionGroup(parent, key, title, initOpen) {
        groupOpen[key] = initOpen;
        var panel = mk("div", "panel panel-default");
        var heading = mk("div", "panel-heading accordion-heading");
        heading.id = "collapse-header-" + key;
        heading.setAttribute("id", "collapse-header-" + key);
        var tri = mk("span", "expand-hint", initOpen ? "\u25be" : "\u25b8");
        heading.appendChild(tri);
        heading.appendChild(mk("span", "panel-title", title));
        var bodyWrap = mk("div", initOpen ? "panel-collapse collapse in" : "panel-collapse collapse");
        bodyWrap.id = "collapse-" + key;
        bodyWrap.setAttribute("id", "collapse-" + key);
        var inner = mk("div", "panel-collapse-inner");
        bodyWrap.appendChild(inner);
        panel.appendChild(heading);
        panel.appendChild(bodyWrap);
        parent.appendChild(panel);
        heading.addEventListener("click", function (ev) {
          ev.preventDefault();
          onGroupHeaderClick(key);
        });
        groupRefs[key] = { panel: panel, heading: heading, tri: tri, bodyWrap: bodyWrap, inner: inner };
      }

      var tabLiMap = {};

      function buildRightTabs() {
        clearNode(rightTabsEl);
        rightTabsEl.className = "nav nav-tabs";
        rightTabsEl.setAttribute("class", "nav nav-tabs");
        var defs = [
          { key: "system", label: "System Stats" },
          { key: "history", label: "History Stats" },
          { key: "app", label: "App Stats" }
        ];
        tabLiMap = {};
        for (var i = 0; i < defs.length; i++) {
          (function (d) {
            var li = mk("li", d.key === "system" ? "active" : "");
            var a = mk("a", "", d.label);
            a.setAttribute("href", d.key === "history" ? "#history" : (d.key === "app" ? "#appstats" : "#checkin"));
            a.addEventListener("click", function (ev) {
              ev.preventDefault();
              switchPane(d.key, true);
            });
            li.appendChild(a);
            rightTabsEl.appendChild(li);
            tabLiMap[d.key] = li;
          })(defs[i]);
        }
      }

      function updateTabsActive() {
        for (var k in tabLiMap) {
          if (Object.prototype.hasOwnProperty.call(tabLiMap, k)) {
            tabLiMap[k].className = (k === activePane) ? "active" : "";
          }
        }
      }

      function renderSystemPane() {
        var p = mk("p");
        p.appendChild(document.createTextNode("Duration / Realtime: "));
        var rtSpan = mk("span", "", sysData.realtime_text || "");
        rtSpan.id = "realtime";
        rtSpan.setAttribute("id", "realtime");
        p.appendChild(rtSpan);
        panelBody.appendChild(p);

        var secs = sysData.sections || [];
        for (var i = 0; i < secs.length; i++) {
          var sec = secs[i];
          if (sec.kind === "sorted-apps" || sec.id === "sorted-apps-section") buildSortedAppsSection(sec);
          else renderSection(sec, "system", panelBody);
        }
        syncSortedAppsSection(false);
        for (var k in sectionNodes) {
          if (Object.prototype.hasOwnProperty.call(sectionNodes, k) && sectionNodes[k].pane === "system") {
            applyEntryVisual(sectionNodes[k]);
          }
        }
      }

      function buildSortedAppsSection(sec) {
        var ih = mk("div", "summary-title-inline");
        ih.id = "sorted-apps-section";
        ih.setAttribute("id", "sorted-apps-section");
        var icon = mk("span", "show-hide-inline", "+");
        ih.appendChild(icon);
        var tspan = mk("span");
        tspan.id = "sorted-apps-section-title";
        tspan.setAttribute("id", "sorted-apps-section-title");
        ih.appendChild(tspan);
        var body = mk("div", "sliding");
        body.id = "sorted-apps-body";
        body.setAttribute("id", "sorted-apps-body");
        body.style.display = "none";
        var inner = mk("div");
        inner.id = "sorted-apps";
        inner.setAttribute("id", "sorted-apps");
        body.appendChild(inner);
        panelBody.appendChild(ih);
        panelBody.appendChild(body);
        ih.style.display = "none";

        var entry = {
          secId: "sorted-apps-section",
          key: openKey("system", "sorted-apps-section"),
          pane: "system",
          sec: sec,
          heading: ih,
          body: body,
          target: ih,
          iconEl: icon,
          titleSpanEl: tspan,
          innerEl: inner,
          collapsible: true,
          isSortedApps: true,
          open: false
        };
        sectionNodes["sorted-apps-section"] = entry;
        ih.addEventListener("click", function () { toggleSection("sorted-apps-section"); });
      }

      function buildSortedTableInner(entry, displayName, type) {
        clearNode(entry.innerEl);
        var ordered = getOrderedApps();
        var rows = [];
        for (var i = 0; i < ordered.length; i++) {
          var a = ordered[i];
          var val = a.sort_vals ? a.sort_vals[sortKey] : undefined;
          if (!val) continue;
          var vstr = type === "duration" ? jsFormatDuration(val) : (type === "percentage" ? (Number(val).toFixed(2) + "%") : String(val));
          rows.push({ c: [String(a.name || ""), String(a.uid), vstr] });
        }
        if (rows.length === 0) {
          entry.innerEl.appendChild(mk("p", "", "No data found"));
          return;
        }
        var dt = {
          id: "",
          classes: ["to-datatable"],
          headers: ["Name", "Uid", displayName],
          ht: ["th", "th", "th"],
          hc: ["", "", type || ""],
          hti: [],
          cw: [],
          nk: [],
          rows: rows,
          page_size: 5
        };
        var built = buildDataTable(dt, "sorted-apps-dt|" + sortKey, "Sorted by " + displayName + ":", function () { return entry.body; });
        entry.innerEl.appendChild(built.root);
      }

      function syncSortedAppsSection() {
        var entry = sectionNodes["sorted-apps-section"];
        var li = liByGroup.system["sorted-apps-section"];
        if (sortKey === "name") {
          if (entry) {
            entry.open = false;
            openSections[entry.key] = false;
            entry.heading.style.display = "none";
            entry.body.style.display = "none";
            entry.iconEl.textContent = "+";
            toggleClass(entry.heading, "summary-title-highlight", false);
          }
          if (li) {
            li.style.display = "none";
            li.textContent = sysSidebarOrigText["sorted-apps-section"] || li.textContent;
            toggleClass(li, "list-item-active", false);
          }
          return;
        }
        var opt = null;
        for (var i = 0; i < sortOptions.length; i++) if (sortOptions[i].value === sortKey) opt = sortOptions[i];
        var displayName = opt ? opt.label : sortKey;
        var type = opt ? (opt.type || "") : "";
        if (li) {
          li.style.display = "";
          li.textContent = "Sorted by " + displayName;
        }
        if (entry) {
          entry.heading.style.display = "";
          entry.titleSpanEl.textContent = "Sorted by " + displayName + ":";
          buildSortedTableInner(entry, displayName, type);
          entry.open = true;
          openSections[entry.key] = true;
          applyEntryVisual(entry);
        }
      }

      function renderHistoryPane() {
        var h4 = mk("h4", "", "Number of times unplugged: " + String(histData.count !== undefined ? histData.count : (histData.summaries || []).length));
        h4.id = "top";
        h4.setAttribute("id", "top");
        panelBody.appendChild(h4);
        var sums = histData.summaries || [];
        for (var i = 0; i < sums.length; i++) {
          (function (s, idx) {
            var ov = s.overview || {};
            var a = mk("a");
            a.id = "top-link-" + idx;
            a.setAttribute("id", "top-link-" + idx);
            a.setAttribute("href", "#");
            a.appendChild(mk("ul", "", "Summary " + idx));
            a.addEventListener("click", function (ev) {
              ev.preventDefault();
              showHistorySummary(idx);
            });
            panelBody.appendChild(a);
            panelBody.appendChild(document.createTextNode(String(ov.level_drop) + " pct drop @ "));
            panelBody.appendChild(mk("b", "", String(ov.rate_text) + " %/hr"));
            panelBody.appendChild(document.createTextNode(" over " + String(ov.duration_text) + " "));
            panelBody.appendChild(document.createElement("br"));
            var tm = mk("div");
            tm.id = "tm-range-" + idx;
            tm.setAttribute("id", "tm-range-" + idx);
            tm.appendChild(document.createTextNode("("));
            tm.appendChild(mk("span", "", ov.start_text || ""));
            tm.appendChild(document.createTextNode(" - "));
            tm.appendChild(mk("span", "", ov.end_text || ""));
            tm.appendChild(document.createTextNode(")"));
            panelBody.appendChild(tm);
          })(sums[i], i);
        }
        panelBody.appendChild(document.createElement("hr"));

        currentSummaryWrapperEl = null;
        var cs = sums[currentHistorySummary];
        if (cs) {
          var wrap = mk("div", "summary-wrapper");
          wrap.id = "history-summary-" + currentHistorySummary;
          wrap.setAttribute("id", "history-summary-" + currentHistorySummary);
          var h3 = mk("h3");
          h3.appendChild(mk("b", "", "Summary " + currentHistorySummary));
          wrap.appendChild(h3);
          var secs = cs.sections || [];
          for (var j = 0; j < secs.length; j++) renderSection(secs[j], "history", wrap);
          panelBody.appendChild(wrap);
          currentSummaryWrapperEl = wrap;
          for (var k in sectionNodes) {
            if (Object.prototype.hasOwnProperty.call(sectionNodes, k) && sectionNodes[k].pane === "history") {
              applyEntryVisual(sectionNodes[k]);
            }
          }
        }
      }

      function renderAppPane() {
        currentSummaryWrapperEl = null;
        var profile = getCurrentProfile();
        if (!profile) {
          var na = mk("div", "noAppSelected");
          na.appendChild(mk("span", "", "Please choose an application."));
          panelBody.appendChild(na);
          return;
        }
        var container = mk("div");
        container.id = "selectedAppStats";
        container.setAttribute("id", "selectedAppStats");
        panelBody.appendChild(container);
        var secs = profile.sections || [];
        for (var i = 0; i < secs.length; i++) renderSection(secs[i], "app", container);
        for (var k in sectionNodes) {
          if (Object.prototype.hasOwnProperty.call(sectionNodes, k) && sectionNodes[k].pane === "app") {
            applyEntryVisual(sectionNodes[k]);
          }
        }
      }

      function renderPane(pane) {
        clearNode(panelBody);
        sectionNodes = {};
        currentSummaryWrapperEl = null;
        if (pane === "history") renderHistoryPane();
        else if (pane === "app") renderAppPane();
        else renderSystemPane();
      }

      function switchPane(pane, resetScroll) {
        if (pane !== "system" && pane !== "history" && pane !== "app") pane = "system";
        activePane = pane;
        try { ctx.state.tablePanel = pane; } catch (e) {}
        updateTabsActive();
        renderPane(pane);
        if (resetScroll) panelBody.scrollTop = 0;
      }

      function scrollToElInPanel(targetEl) {
        if (!targetEl) return;
        var top = 0;
        try {
          top = targetEl.getBoundingClientRect().top - panelBody.getBoundingClientRect().top + panelBody.scrollTop - 30;
        } catch (e) {
          var n = targetEl;
          top = 0;
          while (n && n !== panelBody) {
            top += (n.offsetTop || 0);
            n = n.offsetParent || n.parentNode;
          }
          top = top - 30;
        }
        panelBody.scrollTop = Math.max(0, top);
      }

      function findSectionInData(pane, sectionId) {
        var list = [];
        if (pane === "system") list = sysData.sections || [];
        else if (pane === "history") {
          var sums = histData.summaries || [];
          list = (sums[currentHistorySummary] && sums[currentHistorySummary].sections) || [];
        } else if (pane === "app") {
          var p = getCurrentProfile();
          list = (p && p.sections) || [];
        }
        for (var i = 0; i < list.length; i++) {
          if (list[i].id === sectionId) return list[i];
        }
        return null;
      }

      function jumpToSection(pane, sectionId, optExpand) {
        var meta = findSectionInData(pane, sectionId);
        if (!meta) return false;
        if (activePane !== pane) switchPane(pane, true);
        var entry = sectionNodes[sectionId];
        if (!entry) return false;
        if (entry.collapsible) {
          var curShowing = entry.open;
          var toExpand = !curShowing && optExpand !== false;
          var toCollapse = curShowing && optExpand !== true;
          if (toExpand) setSectionOpen(sectionId, true);
          if (toCollapse) setSectionOpen(sectionId, false);
        }
        scrollToElInPanel(entry.target);
        return true;
      }

      function showHistorySummary(idx) {
        var sums = histData.summaries || [];
        var next = Number(idx);
        if (!isFinite(next)) next = 0;
        next = Math.floor(next);
        if (sums.length > 0) {
          if (next < 0) next = 0;
          if (next >= sums.length) next = sums.length - 1;
        } else {
          next = 0;
        }
        currentHistorySummary = next;
        if (historySelEl) historySelEl.value = String(currentHistorySummary);
        syncHistoryGroupVisibility();
        switchPane("history", true);
        if (currentSummaryWrapperEl) scrollToElInPanel(currentSummaryWrapperEl);
      }

      var sortSel, pickerBtn, clearBtn, appFiltered;
      var appDropEl = null, appDropInput = null, appDropList = null;
      var appDropOpen = false, appDropActive = 0, appDropFiltered = [];

      function appOptionLabel(a) {
        return (a.option_label && String(a.option_label).length) ? String(a.option_label) : (String(a.name || "") + " (Uid: " + a.uid + ")");
      }

      function closeAppDrop() {
        if (!appDropOpen) return;
        appDropOpen = false;
        if (appDropEl && appDropEl.parentNode) appDropEl.parentNode.removeChild(appDropEl);
        document.removeEventListener("mousedown", onDocMouseDownForDrop, false);
      }

      function onDocMouseDownForDrop(ev) {
        var t = ev.target;
        if (appDropEl && appDropEl.contains(t)) return;
        if (pickerBtn && (t === pickerBtn || pickerBtn.contains(t))) return;
        if (clearBtn && (t === clearBtn || clearBtn.contains(t))) return;
        closeAppDrop();
      }

      function renderAppDropList() {
        if (!appDropList) return;
        clearNode(appDropList);
        var q = appDropInput ? String(appDropInput.value || "").toLowerCase() : "";
        var terms = q.split(/\s+/).filter(function (x) { return x.length > 0; });
        var ordered = getOrderedApps();
        var filtered = [];
        for (var i = 0; i < ordered.length; i++) {
          var lbl = appOptionLabel(ordered[i]).toLowerCase();
          var ok = true;
          for (var t = 0; t < terms.length; t++) if (lbl.indexOf(terms[t]) === -1) { ok = false; break; }
          if (ok) filtered.push(ordered[i]);
        }
        appDropFiltered = filtered;
        if (appDropActive >= filtered.length) appDropActive = Math.max(0, filtered.length - 1);
        for (var j = 0; j < filtered.length; j++) {
          (function (a, idx) {
            var li = mk("li", idx === appDropActive ? "bh-active" : "", appOptionLabel(a));
            li.setAttribute("data-bh-uid", String(a.uid));
            li.addEventListener("mousemove", function () {
              if (appDropActive !== idx) {
                appDropActive = idx;
                var kids = appDropList.children;
                for (var c = 0; c < kids.length; c++) kids[c].className = (c === appDropActive) ? "bh-active" : "";
              }
            });
            li.addEventListener("click", function (ev) {
              ev.preventDefault();
              selectApp(Number(a.uid));
            });
            appDropList.appendChild(li);
          })(filtered[j], j);
        }
      }

      function openAppDrop() {
        if (appDropOpen) return;
        appDropOpen = true;
        appDropActive = 0;
        appDropEl = mk("div", "bh-select2-drop");
        var sw = mk("div", "bh-drop-search-wrap");
        appDropInput = mk("input", "bh-drop-search");
        appDropInput.type = "text";
        sw.appendChild(appDropInput);
        appDropList = mk("ul", "bh-drop-results");
        appDropEl.appendChild(sw);
        appDropEl.appendChild(appDropList);
        document.body.appendChild(appDropEl);

        var rect = pickerBtn.getBoundingClientRect();
        var w = Math.max(rect.width, 220);
        var left = rect.left;
        if (left + w > window.innerWidth - 4) left = Math.max(4, window.innerWidth - w - 4);
        appDropEl.style.left = left + "px";
        appDropEl.style.width = w + "px";
        appDropEl.style.top = (rect.bottom + 1) + "px";

        appDropInput.addEventListener("input", function () {
          appDropActive = 0;
          renderAppDropList();
        });
        appDropInput.addEventListener("keydown", function (ev) {
          var key = ev.key || ev.keyCode;
          if (key === "ArrowDown" || key === 40) {
            ev.preventDefault();
            if (appDropFiltered.length) appDropActive = (appDropActive + 1) % appDropFiltered.length;
            renderAppDropList();
          } else if (key === "ArrowUp" || key === 38) {
            ev.preventDefault();
            if (appDropFiltered.length) appDropActive = (appDropActive - 1 + appDropFiltered.length) % appDropFiltered.length;
            renderAppDropList();
          } else if (key === "Enter" || key === 13) {
            ev.preventDefault();
            if (appDropFiltered[appDropActive]) selectApp(Number(appDropFiltered[appDropActive].uid));
          } else if (key === "Escape" || key === 27) {
            ev.preventDefault();
            closeAppDrop();
            if (pickerBtn) pickerBtn.focus();
          }
        });

        renderAppDropList();
        document.addEventListener("mousedown", onDocMouseDownForDrop, false);
        try { appDropInput.focus(); } catch (e) {}
      }

      function clearAppOpenSections() {
        for (var k in openSections) {
          if (Object.prototype.hasOwnProperty.call(openSections, k) && k.indexOf("app::") === 0) delete openSections[k];
        }
      }

      function selectApp(uid) {
        selectedUid = Number(uid);
        if (!isFinite(selectedUid)) return;
        state.selectedUid = selectedUid;
        closeAppDrop();
        var a = appByUid[selectedUid];
        var label = a ? appOptionLabel(a) : ("Uid: " + selectedUid);
        pickerBtn.textContent = label;
        pickerBtn.style.color = "#444";
        clearBtn.style.display = "block";
        appFiltered.textContent = "filtered for UID " + selectedUid;
        appFiltered.style.display = "block";
        clearAppOpenSections();
        if (groupRefs.app) buildAppSidebarContent(groupRefs.app.inner);
        if (typeof ctx.renderTimeline === "function") {
          ctx.renderTimeline();
        }
        switchPane("app", true);
        var misc = sectionNodes["miscSummary"];
        if (misc) scrollToElInPanel(misc.target);
        else panelBody.scrollTop = 0;
      }

      function clearAppSelection() {
        selectedUid = null;
        state.selectedUid = null;
        closeAppDrop();
        pickerBtn.textContent = "Choose an application";
        clearBtn.style.display = "none";
        appFiltered.textContent = "";
        appFiltered.style.display = "none";
        pickerBtn.style.color = "#999";
        clearAppOpenSections();
        if (groupRefs.app) buildAppSidebarContent(groupRefs.app.inner);
        if (typeof ctx.renderTimeline === "function") {
          ctx.renderTimeline();
        }
        switchPane("system", true);
      }

      function onSortSelChange() {
        sortKey = sortSel.value || "name";
        state.appSort = sortKey;
        if (appDropOpen) renderAppDropList();
        if (sortKey === "name") {
          syncSortedAppsSection();
          return;
        }
        var rebuilt = false;
        if (activePane !== "system") {
          switchPane("system", true);
          rebuilt = true;
        }
        if (!rebuilt) syncSortedAppsSection();
        setSectionOpen("sorted-apps-section", true);
        if (sectionNodes["sorted-apps-section"]) scrollToElInPanel(sectionNodes["sorted-apps-section"].target);
      }

      function mountLeftSidebar() {
        var oldSort = els.appSortSel || document.getElementById("tl-app-sort");
        var oldPick = els.appPickerBtn || document.getElementById("tl-app-picker-btn");
        var oldClear = els.appClearBtn || document.getElementById("tl-app-clear");
        var oldFiltered = els.appFiltered || document.getElementById("tl-app-filtered");

        sortSel = oldSort ? oldSort.cloneNode(false) : document.createElement("select");
        sortSel.id = "tl-app-sort";
        sortSel.setAttribute("id", "tl-app-sort");
        sortSel.className = "bh-select2-native";
        pickerBtn = oldPick ? oldPick.cloneNode(false) : document.createElement("button");
        pickerBtn.type = "button";
        pickerBtn.id = "tl-app-picker-btn";
        pickerBtn.setAttribute("id", "tl-app-picker-btn");
        pickerBtn.className = "bh-select2-choice";
        pickerBtn.textContent = "Choose an application";
        pickerBtn.style.color = "#999";
        clearBtn = oldClear ? oldClear.cloneNode(false) : document.createElement("button");
        clearBtn.type = "button";
        clearBtn.id = "tl-app-clear";
        clearBtn.setAttribute("id", "tl-app-clear");
        clearBtn.className = "bh-select2-clear";
        clearBtn.textContent = "\u00d7";
        clearBtn.style.display = "none";
        appFiltered = oldFiltered || document.createElement("div");
        appFiltered.id = "tl-app-filtered";
        appFiltered.setAttribute("id", "tl-app-filtered");

        els.appSortSel = sortSel;
        els.appPickerBtn = pickerBtn;
        els.appClearBtn = clearBtn;
        els.appFiltered = appFiltered;

        clearNode(sortSel);
        for (var i = 0; i < sortOptions.length; i++) {
          var so = sortOptions[i];
          var op = mk("option", "", so.label);
          op.value = so.value;
          sortSel.appendChild(op);
        }
        sortSel.value = sortKey;
        sortSel.addEventListener("change", onSortSelChange);

        clearNode(sidebar);
        sidebar.className = "table-sidebar col-xs-3";

        var appBox = mk("div");
        appBox.id = "bh-app-selector";
        appBox.setAttribute("id", "bh-app-selector");
        appBox.appendChild(mk("label", "", "App Selection"));
        var sortLine = mk("div", "bh-sort-label-row");
        sortLine.appendChild(mk("span", "", "Sort apps by"));
        appBox.appendChild(sortLine);
        var sortWrap = mk("div", "bh-select2-sort-wrap");
        sortWrap.appendChild(sortSel);
        appBox.appendChild(sortWrap);
        var appWrap = mk("div", "bh-app-select-wrap");
        appWrap.appendChild(pickerBtn);
        appWrap.appendChild(clearBtn);
        appBox.appendChild(appWrap);
        sidebar.appendChild(appBox);

        appFiltered.style.display = selectedUid !== null ? "block" : "none";
        sidebar.appendChild(appFiltered);

        var tablesLbl = mk("label", "bh-tables-label", "Tables");
        sidebar.appendChild(tablesLbl);

        var acc = mk("div", "panel-group table-indices");
        acc.id = "accordion";
        acc.setAttribute("id", "accordion");
        buildAccordionGroup(acc, "system", "System Stats", true);
        buildAccordionGroup(acc, "history", "History Stats", false);
        buildAccordionGroup(acc, "app", "App Stats", false);
        sidebar.appendChild(acc);

        buildSystemSidebarList(groupRefs.system.inner);
        buildHistorySidebarContent(groupRefs.history.inner);
        buildAppSidebarContent(groupRefs.app.inner);
        syncAllGroupUi();

        pickerBtn.addEventListener("click", function (ev) {
          ev.preventDefault();
          ev.stopPropagation();
          if (appDropOpen) closeAppDrop();
          else openAppDrop();
        });
        clearBtn.addEventListener("click", function (ev) {
          ev.preventDefault();
          ev.stopPropagation();
          clearAppSelection();
        });

        if (selectedUid !== null && selectedUid !== undefined && isFinite(Number(selectedUid))) {
          selectedUid = Number(selectedUid);
          state.selectedUid = selectedUid;
          var curA = appByUid[selectedUid];
          pickerBtn.textContent = curA ? appOptionLabel(curA) : ("Uid: " + selectedUid);
          pickerBtn.style.color = "#444";
          clearBtn.style.display = "block";
          appFiltered.textContent = "filtered for UID " + selectedUid;
          appFiltered.style.display = "block";
          buildAppSidebarContent(groupRefs.app.inner);
        }
      }

      function mountRightPanel() {
        tableWrap.className = "bh-table-wrap col-xs-9";
        clearNode(tableWrap);
        var row = mk("div", "row");
        panelTables = mk("div", "panel panel-default panel-tabs");
        panelTables.id = "panel-tables";
        panelTables.setAttribute("id", "panel-tables");
        panelTables.style.height = "800px";

        var heading = mk("div", "panel-heading");
        if (!rightTabsEl) {
          rightTabsEl = mk("div", "nav nav-tabs");
          rightTabsEl.id = "tl-right-tabs";
          rightTabsEl.setAttribute("id", "tl-right-tabs");
        }
        heading.appendChild(rightTabsEl);
        panelTables.appendChild(heading);
        buildRightTabs();

        panelBody.className = "panel-body";
        panelBody.setAttribute("class", "panel-body");
        clearNode(panelBody);
        panelTables.appendChild(panelBody);

        resizerEl = mk("div", "bh-panel-resizer");
        resizerEl.addEventListener("mousedown", function (ev) {
          ev.preventDefault();
          var startY = ev.clientY;
          var startH = panelTables.getBoundingClientRect().height || 800;
          var move = function (e) {
            var h = Math.max(250, startH + (e.clientY - startY));
            panelTables.style.height = h + "px";
          };
          var up = function () {
            document.removeEventListener("mousemove", move, false);
            document.removeEventListener("mouseup", up, false);
          };
          document.addEventListener("mousemove", move, false);
          document.addEventListener("mouseup", up, false);
        });
        panelTables.appendChild(resizerEl);
        row.appendChild(panelTables);
        tableWrap.appendChild(row);
      }

      mountRightPanel();
      mountLeftSidebar();
      switchPane("system", true);

      var handle = {
        refreshAfterTimelineRender: function () {},
        selectApp: selectApp,
        clearApp: clearAppSelection,
        jumpToSection: jumpToSection,
        showHistorySummary: showHistorySummary,
        switchPane: switchPane,
        toggleSection: toggleSection,
        getLastCopyText: function () { return lastCopyText; }
      };
      try { window.__bhTablesUIHandle = handle; } catch (e) {}
      return handle;
    }
  };
})();
