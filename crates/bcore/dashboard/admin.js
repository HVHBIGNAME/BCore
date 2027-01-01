"use strict";

const byId = id => document.getElementById(id);
const set = (id, text) => { byId(id).textContent = text; };
const integer = new Intl.NumberFormat("ru");
const chunksPlural = new Intl.PluralRules("ru");
const time = new Intl.DateTimeFormat("ru", { timeStyle: "medium" });
const fixed = (value, precision = 2) => value.toFixed(precision).replace(".", ",");
const measured = value => value > 0 && value < .005 ? "< 0,01 мс" : `${fixed(value)} мс`;
const labels = {
  starting: "Запуск", running: "В сети", stalled: "Задержка тиков",
  stopping: "Остановка", offline: "Нет связи", paused: "На паузе",
};
const difficulties = ["Мирная", "Лёгкая", "Нормальная", "Сложная"];
const refresh = byId("refresh");
const auto = byId("auto");
const ranges = document.querySelectorAll("[data-minutes]");
let minutes = 1;
let snapshot;
let timer;

function duration(ms) {
  if (ms == null) return "—";
  const seconds = Math.floor(ms / 1000);
  const hours = Math.floor(seconds / 3600);
  const mins = Math.floor(seconds / 60) % 60;
  return hours ? `${hours} ч ${mins} мин` : `${mins} мин ${seconds % 60} с`;
}

function worldTime(ticks) {
  const hour = Math.floor(ticks / 1000 + 6) % 24;
  const minute = Math.floor(ticks % 1000 * 60 / 1000);
  byId("sky").classList.toggle("night", ticks >= 13000 && ticks < 23000);
  return [hour, minute].map(n => String(n).padStart(2, "0")).join(":");
}

function showRoster(players, max) {
  set("count", `${players.length} / ${max}`);
  set("empty", "Сейчас на сервере никого нет.");
  byId("empty").hidden = players.length > 0;
  const rows = players.map(name => {
    const row = document.createElement("li");
    row.dataset.initial = Array.from(name)[0]?.toUpperCase() || "·";
    row.textContent = name;
    return row;
  });
  byId("roster").replaceChildren(...rows);
}

function plot(history) {
  const latest = history.at(-1);
  byId("waiting").hidden = Boolean(latest);
  byId("point").setAttribute("visibility", latest ? "visible" : "hidden");
  if (!latest) {
    set("waiting", "Первый замер займёт около 5 секунд");
    for (const id of ["start", "middle", "end"]) set(id, "");
    for (const id of ["area", "line"]) byId(id).removeAttribute("d");
    byId("chart").setAttribute("aria-label", "Пока нет замеров TPS");
    return;
  }
  const span = minutes * 60000;
  const start = latest.end_ms - span;
  const visible = history.filter(r => r.end_ms > start);
  const x = ms => Math.max(0, (ms - start) * 600 / span);
  const y = tps => 160 - Math.min(tps, 20) * 8;
  const first = x(visible[0].end_ms - visible[0].elapsed_ms);
  // Each step spans one measured interval. Keep the time before startup blank.
  const path = visible.map((r, i) =>
    `${i ? "V" : `M${first} `}${y(r.tps)}H${x(r.end_ms)}`
  ).join("");
  byId("line").setAttribute("d", path);
  byId("area").setAttribute("d", `${path}V160H${first}Z`);
  byId("point").setAttribute("cy", y(latest.tps));
  const minimum = Math.min(...visible.map(r => r.tps));
  byId("chart").setAttribute("aria-label",
    `За ${minutes} мин. Замеров TPS: ${visible.length}. Минимум ${fixed(minimum, 1)}, последний ${fixed(latest.tps, 1)}`);
  set("start", `−${minutes} мин`);
  set("middle", minutes === 1 ? "−30 с" : "−2 мин 30 с");
  set("end", "Последний замер");
}

function showPerformance(ticks) {
  const report = ticks.history.at(-1);
  set("tps", report ? fixed(report.tps, 1) : "—");
  set("average", report ? measured(report.avg_gameplay_ms) : "—");
  set("peak", report ? measured(report.max_gameplay_ms) : "—");
  set("uptime", duration(ticks.uptime_ms));
  set("total", integer.format(ticks.total_ticks));
  set("caption", report
    ? `Игровая логика за тик · Тиков: ${report.ticks} за ${fixed(report.elapsed_ms / 1000)} с. Цель — 20 TPS.`
    : "Время игровой логики за один тик. Цель — 20 тиков в секунду.");
  plot(ticks.history);
}

function showState(state, message = "") {
  byId("status").dataset.state = state;
  set("status", labels[state]);
  byId("notice").hidden = !message;
  set("notice", message);
}

function validReport(report) {
  return [report.ticks, report.end_ms, report.elapsed_ms, report.tps, report.avg_gameplay_ms,
    report.max_gameplay_ms].every(n => Number.isFinite(n) && n >= 0);
}

function render(data) {
  const { ticks, chunks, players, status } = data;
  const numbers = [chunks?.cached, chunks?.pending, ticks?.total_ticks, data.day_time, data.max_players,
    data.data_version, data.protocol, data.view_distance, data.difficulty];
  if (!Array.isArray(players) || !players.every(name => typeof name === "string") ||
      typeof data.minecraft !== "string" || !numbers.every(n => Number.isInteger(n) && n >= 0) ||
      data.difficulty >= difficulties.length || !Array.isArray(ticks.history) ||
      ticks.history.length > 60 || !ticks.history.every(validReport) ||
      !["starting", "running", "stopping", "stalled"].includes(status)) {
    throw new SyntaxError("Некорректные данные сервера");
  }
  showPerformance(ticks);
  showRoster(players, data.max_players);
  set("version", `Minecraft Java ${data.minecraft} · Протокол ${data.protocol} · Данные ${data.data_version}`);
  set("clock", worldTime(data.day_time));
  set("difficulty", difficulties[data.difficulty]);
  const unit = { one: "чанк", few: "чанка", many: "чанков" }[chunksPlural.select(data.view_distance)];
  set("distance", `${data.view_distance} ${unit}`);
  set("cached", integer.format(chunks.cached));
  set("pending", integer.format(chunks.pending));
  set("updated", `Обновлено в ${time.format(new Date())}`);
  snapshot = data;
  showSnapshotStatus();
}

function showSnapshotStatus() {
  if (snapshot?.status === "stalled") {
    const age = snapshot.ticks.last_tick_age_ms;
    showState("stalled", age == null ? "Первый тик ещё не завершился."
      : `Последний тик завершился ${fixed(age / 1000, 1)} с назад.`);
  } else if (snapshot?.status === "stopping") {
    showState("stopping");
  } else if (!automatic()) {
    showState("paused", "Автообновление выключено. Для нового замера нажмите «Обновить».");
  } else if (snapshot) {
    showState(snapshot.status);
  }
}

function automatic() {
  return auto.getAttribute("aria-pressed") === "true";
}

async function update() {
  clearTimeout(timer);
  if (refresh.disabled) return;
  refresh.disabled = true;
  const request = new AbortController();
  const cancel = setTimeout(() => request.abort(), 4000);
  try {
    const response = await fetch("/runtime", {
      cache: "no-store", mode: "same-origin", redirect: "error", signal: request.signal,
    });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    render(await response.json());
  } catch (error) {
    let reason = "Сервер недоступен.";
    if (request.signal.aborted) reason = "Истекло время ожидания.";
    else if (error instanceof SyntaxError) reason = "Не удалось прочитать данные сервера.";
    else if (error.message.startsWith("HTTP ")) reason = `Сервер вернул ${error.message}.`;
    const last = snapshot ? " Показаны последние полученные данные." : " Проверьте адрес и запуск BCore.";
    showState("offline", reason + last);
  } finally {
    clearTimeout(cancel);
    refresh.disabled = false;
    if (automatic() && !document.hidden) timer = setTimeout(update, 5000);
  }
}

auto.addEventListener("click", () => {
  auto.setAttribute("aria-pressed", String(!automatic()));
  if (automatic()) update();
  else {
    clearTimeout(timer);
    if (byId("status").dataset.state !== "offline") showSnapshotStatus();
  }
});
document.addEventListener("visibilitychange", () => {
  clearTimeout(timer);
  if (!document.hidden && automatic()) update();
});
for (const button of ranges) {
  button.addEventListener("click", () => {
    minutes = Number(button.dataset.minutes);
    for (const item of ranges) item.setAttribute("aria-pressed", String(button === item));
    if (snapshot) plot(snapshot.ticks.history);
  });
}
refresh.addEventListener("click", update);
set("host", location.host);
update();
