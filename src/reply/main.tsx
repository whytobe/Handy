import React, { useEffect, useRef, useState } from "react";
import ReactDOM from "react-dom/client";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { listen } from "@tauri-apps/api/event";
import { useTranslation } from "react-i18next";
import {
  ArrowLeft,
  Check,
  Copy,
  CornerDownLeft,
  Eye,
  LoaderCircle,
  Mic,
  Pencil,
  RefreshCw,
  ScanSearch,
  Sparkles,
  TriangleAlert,
  X,
} from "lucide-react";
import { Button } from "@/components/ui/Button";
import { Textarea } from "@/components/ui/Textarea";
import { copyToClipboard } from "@/components/settings/history/clipboard";
import {
  applyTheme,
  getStoredTheme,
  syncThemeFromSettings,
} from "@/lib/utils/theme";
import { commands, type ReplyState, type Theme } from "@/bindings";
import { ReplyElapsed, useReplyProgress } from "./useReplyProgress";
import { ReplyAttribution, type AttributionAction } from "./ReplyAttribution";
import "@/App.css";
import "@/i18n";

applyTheme(getStoredTheme());
void syncThemeFromSettings();
void listen<Theme>("theme-changed", ({ payload }) => applyTheme(payload));

type Action =
  | AttributionAction
  | "select"
  | "insert"
  | "retry"
  | "vision"
  | "close";
const nameKey = "settings.general.shortcut.bindings.smart_reply.name";

const errorKeys: Record<string, string> = {
  capture: "replyPanel.captureError",
  no_draft: "replyPanel.noDraft",
  provider: "replyPanel.providerError",
  timeout: "replyPanel.timeoutError",
  focus: "replyPanel.focusError",
  vision: "replyPanel.visionError",
  insert: "replyPanel.insertError",
};

function Inspector({ state }: { state: ReplyState }) {
  const { t, i18n } = useTranslation();
  const [copied, setCopied] = useState<boolean | null>(null);
  const { image, drafts: _drafts, profile_names: _profiles, ...report } = state;
  const sources: Record<string, string> = {
    manual: t("settings.replyPreferences.manual"),
    remembered: t("settings.replyPreferences.remembered_chats"),
    header: t("replyPanel.chat"),
    title: t("replyPanel.title"),
    app: t("replyPanel.app"),
    participants: t("settings.replyPreferences.participants"),
    keywords: t("settings.replyPreferences.keywords"),
    ambiguous: t("replyPanel.ambiguous"),
    global: t("replyPanel.global"),
  };
  const source = state.detection_source;
  const confidence = ["header", "title", "app", "remembered"].includes(source)
    ? t("replyPanel.high")
    : state.suggested_profile !== null
      ? t("replyPanel.low")
      : "";
  const reason = [sources[source], state.matched_rule, confidence]
    .filter(Boolean)
    .join(" · ");
  const chat = [state.chat_header, state.header_source.toUpperCase()]
    .filter(Boolean)
    .join(" · ");
  const sections = [
    [t("replyPanel.attribution"), state.attribution],
    [t("replyPanel.sent"), state.sent],
    [t("replyPanel.voice"), state.transcript],
    [t("replyPanel.selected"), state.selected],
    [t("replyPanel.prompt"), state.prompt],
    [t("replyPanel.response"), state.response],
    [t("settings.windowContext.mode.options.accessibility"), state.ax],
    [t("settings.windowContext.mode.options.ocr"), state.ocr],
  ];
  const elapsed = new Intl.NumberFormat(i18n.language, {
    style: "unit",
    unit: "millisecond",
  }).format(state.elapsed_ms);
  return (
    <div className="space-y-3">
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-small text-ink-2">
        {[
          [t("replyPanel.app"), state.app || "—"],
          [t("replyPanel.chat"), chat || "—"],
          [t("replyPanel.reason"), reason || "—"],
          [
            t("settings.windowContext.mode.title"),
            t(`settings.windowContext.mode.options.${state.mode}`),
          ],
          [t("settings.postProcessing.api.provider.title"), state.provider],
          [t("tray.model"), state.model],
          [t("replyPanel.time"), elapsed],
          [t("replyPanel.tokens"), state.tokens?.toLocaleString() ?? "—"],
        ].map(([label, value]) => (
          <React.Fragment key={label}>
            <dt>{label}</dt>
            <dd className="text-end break-words text-text">{value}</dd>
          </React.Fragment>
        ))}
      </dl>
      {state.sidebar_filtered && (
        <p className="text-small text-moss">{t("replyPanel.filtered")}</p>
      )}
      <div className="divide-y divide-line rounded-card border border-line">
        {sections.map(([title, value]) => (
          <details key={title} className="px-3 py-2 text-small">
            <summary className="cursor-pointer font-medium">
              {title}
              <span className="ms-2 text-ink-3 tabular-nums">
                {Array.from(value).length.toLocaleString()}
              </span>
            </summary>
            <pre
              dir="auto"
              className="my-2 select-text whitespace-pre-wrap break-words font-ui text-ink-2"
            >
              {value || "—"}
            </pre>
          </details>
        ))}
        {image && (
          <details className="px-3 py-2 text-small">
            <summary className="cursor-pointer font-medium">
              {t("settings.windowContext.mode.options.vision")}
            </summary>
            <img
              className="my-2 rounded-control"
              src={image}
              alt={t("settings.windowContext.title")}
            />
          </details>
        )}
      </div>
      <Button
        size="sm"
        variant="secondary"
        className="inline-flex items-center gap-2"
        onClick={async () => {
          setCopied(
            await copyToClipboard(JSON.stringify(report, null, 2), {
              writeText,
            }),
          );
        }}
      >
        {copied ? <Check size={14} /> : <Copy size={14} />}
        {copied ? t("settings.debug.liveLogs.copied") : t("replyPanel.copy")}
      </Button>
      {copied === false && (
        <p role="alert" className="text-error text-small">
          {t("settings.history.copyError")}
        </p>
      )}
    </div>
  );
}

function ReplyPanel({
  state,
  refresh,
}: {
  state: ReplyState;
  refresh: () => Promise<void>;
}) {
  const { t } = useTranslation();
  const [drafts, setDrafts] = useState(state.drafts);
  const [index, setIndex] = useState(0);
  const [inspect, setInspect] = useState(!state.drafts.length && !state.busy);
  const [confirm, setConfirm] = useState(false);
  const [editing, setEditing] = useState(false);
  const [failed, setFailed] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const lock = useRef(false);
  const cards = useRef<(HTMLDivElement | null)[]>([]);
  const busy = state.busy || waiting;
  const { progress, resetProgress } = useReplyProgress();
  useEffect(() => {
    if (!busy) resetProgress();
  }, [busy, resetProgress]);
  const selected = drafts[index] ?? "";
  const previous = useRef(state);
  const labels = [
    t("settings.replyPreferences.short"),
    t("settings.replyPreferences.natural"),
    t("settings.replyPreferences.professional"),
  ];
  function switchView() {
    setConfirm(false);
    setInspect(!inspect);
  }
  useEffect(() => {
    if (
      state.profile_index !== previous.current.profile_index ||
      state.reply_as !== previous.current.reply_as ||
      state.reply_to !== previous.current.reply_to ||
      state.manual_target !== previous.current.manual_target ||
      (!state.error && state.response !== previous.current.response) ||
      state.drafts.some((text, i) => text !== previous.current.drafts[i]) ||
      state.drafts.length !== previous.current.drafts.length ||
      (previous.current.busy && !state.busy && !state.error)
    ) {
      setDrafts(state.drafts);
      setIndex(0);
      setEditing(false);
      setInspect(!state.drafts.length && !state.busy);
    }
    previous.current = state;
  }, [state]);

  async function run(action: Action, text = selected) {
    const exclusive = action !== "select" && action !== "close";
    if (exclusive && (lock.current || busy)) return;
    if (action === "insert" && !text.trim()) return;
    if (exclusive) {
      resetProgress();
      lock.current = true;
      setWaiting(true);
    }
    setFailed(false);
    try {
      const result = await commands.replyAction(state.id, action, text);
      if (result.status === "error") {
        setFailed(true);
        return;
      }
      if (action !== "select") await refresh();
    } catch {
      setFailed(true);
    } finally {
      if (exclusive) {
        lock.current = false;
        setWaiting(false);
      }
    }
  }

  function select(i: number) {
    setIndex(i);
    setEditing(false);
    void run("select", drafts[i]);
    if (document.activeElement instanceof HTMLButtonElement)
      document.activeElement.blur();
    cards.current[i]?.scrollIntoView({ block: "nearest" });
  }

  useEffect(() => {
    function key(event: KeyboardEvent) {
      if (event.isComposing || event.defaultPrevented) return;
      if (
        event.target instanceof HTMLSelectElement ||
        event.target instanceof HTMLInputElement
      )
        return;
      if (event.key === "Escape") {
        event.preventDefault();
        if (confirm) setConfirm(false);
        else void run("close");
        return;
      }
      if (confirm) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "r") {
        event.preventDefault();
        if (!event.repeat) void run("retry");
        return;
      }
      if (
        inspect ||
        busy ||
        !drafts.length ||
        event.altKey ||
        event.metaKey ||
        event.ctrlKey ||
        event.shiftKey ||
        event.target instanceof HTMLTextAreaElement
      )
        return;
      const number = Number(event.key);
      if (number >= 1 && number <= drafts.length && !event.repeat) {
        event.preventDefault();
        void run("insert", drafts[number - 1]);
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        select(
          (index + (event.key === "ArrowUp" ? -1 : 1) + drafts.length) %
            drafts.length,
        );
      } else if (
        event.key === "Enter" &&
        !(event.target instanceof HTMLButtonElement) &&
        !event.repeat
      ) {
        event.preventDefault();
        void run("insert");
      }
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });

  return (
    <main className="flex h-full flex-col select-none bg-background font-ui text-text">
      <header
        data-tauri-drag-region
        className="flex shrink-0 items-center gap-2.5 border-b border-line px-4 py-3"
      >
        <span className="rounded-control bg-logo-primary/30 p-2 text-plum">
          <Sparkles size={17} />
        </span>
        <h1 className="shrink-0 font-display font-semibold text-name">
          {t(nameKey)}
        </h1>
        <span className="truncate text-small text-ink-3">{state.app}</span>
        <Button
          variant="ghost"
          size="sm"
          className="ms-auto flex items-center gap-1.5"
          onClick={switchView}
        >
          {inspect ? <ArrowLeft size={15} /> : <ScanSearch size={15} />}
          {inspect ? t("replyPanel.drafts") : t("replyPanel.inspect")}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          aria-label={t("common.close")}
          onClick={() => void run("close")}
        >
          <X size={17} />
        </Button>
      </header>
      {busy && (
        <div className="flex shrink-0 items-center justify-center gap-2 py-2 text-small text-ink-2 tabular-nums">
          <LoaderCircle className="animate-spin" size={16} />
          <span role="status">{progress?.label ?? t("common.loading")}</span>
          {progress && <ReplyElapsed started={progress.started} />}
        </div>
      )}
      <section
        key={String(inspect)}
        className="min-h-0 flex-1 space-y-2.5 overflow-y-auto px-4 py-3"
      >
        <ReplyAttribution state={state} busy={busy || confirm} change={run} />
        {state.truncated && (
          <p className="flex items-center gap-2 rounded-control bg-warning-wash px-3 py-2 text-label">
            <TriangleAlert size={15} className="shrink-0 text-warning" />
            {t("replyPanel.truncated")}
          </p>
        )}
        {!busy && (failed || state.error) && (
          <p
            role="alert"
            className="rounded-control bg-error-wash px-3 py-2 text-small"
          >
            {t(
              failed
                ? "errors.replyFailed"
                : (errorKeys[state.error_reason] ?? "errors.replyFailed"),
            )}
          </p>
        )}
        {inspect ? (
          <Inspector state={state} />
        ) : (
          <>
            {drafts.map((draft, i) => (
              <div
                key={i}
                ref={(el) => {
                  cards.current[i] = el;
                }}
                className={`relative rounded-card border transition-colors ${i === index ? "border-plum bg-logo-primary/10" : "border-line-strong hover:bg-wash"}`}
              >
                <button
                  disabled={busy}
                  type="button"
                  aria-pressed={index === i}
                  onClick={() => select(i)}
                  className="flex w-full cursor-pointer items-start gap-3 rounded-card px-3 py-3 text-start focus-visible:outline-logo-primary disabled:opacity-60"
                >
                  <kbd
                    className={`flex size-6 shrink-0 items-center justify-center rounded-chip border text-label font-semibold ${i === index ? "border-plum bg-plum text-background" : "border-line-strong text-ink-2"}`}
                  >
                    {i + 1}
                  </kbd>
                  <span className="min-w-0 flex-1 pe-7">
                    {drafts.length === 3 && (
                      <span className="block text-small leading-6 font-semibold text-plum">
                        {labels[i]}
                      </span>
                    )}
                    {editing && i === index ? (
                      t("replyPanel.edit")
                    ) : (
                      <span
                        dir="auto"
                        className="block whitespace-pre-wrap break-words text-body leading-relaxed"
                      >
                        {draft}
                      </span>
                    )}
                  </span>
                </button>
                <Button
                  className="absolute end-1.5 top-2"
                  variant="ghost"
                  size="sm"
                  disabled={busy}
                  title={t("replyPanel.edit")}
                  aria-label={t("replyPanel.edit")}
                  onClick={() => {
                    select(i);
                    setEditing(!editing || i !== index);
                  }}
                >
                  {editing && i === index ? (
                    <Check size={15} />
                  ) : (
                    <Pencil size={15} />
                  )}
                </Button>
                {editing && index === i && (
                  <div className="px-3 pb-3">
                    <Textarea
                      autoFocus
                      dir="auto"
                      className="w-full"
                      rows={5}
                      aria-label={t("replyPanel.edit")}
                      disabled={busy}
                      value={draft}
                      onChange={(e) => {
                        const text = e.target.value;
                        setDrafts(drafts.map((d, n) => (n === i ? text : d)));
                        void run("select", text);
                      }}
                    />
                  </div>
                )}
              </div>
            ))}
            {!!drafts.length && (
              <p className="flex items-center gap-2 px-1 py-1 text-small text-ink-2">
                <Mic size={15} className="shrink-0" />
                {t("replyPanel.refine")}
              </p>
            )}
          </>
        )}
      </section>
      <footer className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-line px-4 py-3">
        {confirm ? (
          <>
            <p role="alert" className="w-full text-small text-ink-2">
              {t("replyPanel.confirm")}
            </p>
            <Button variant="outline" onClick={() => setConfirm(false)}>
              {t("tray.cancel")}
            </Button>
            <Button
              variant="warning"
              disabled={busy}
              onClick={() => {
                setConfirm(false);
                void run("vision");
              }}
            >
              {t("replyPanel.vision")}
            </Button>
          </>
        ) : (
          <>
            <Button
              variant="secondary"
              className="flex items-center gap-2"
              disabled={busy}
              onClick={() => void run("retry")}
            >
              <RefreshCw size={15} />
              {t("replyPanel.regenerate")}
              <kbd className="text-label text-ink-3">{"⌘R"}</kbd>
            </Button>
            {inspect ? (
              state.can_retry_vision && (
                <Button
                  variant="outline"
                  className="flex items-center gap-2"
                  disabled={busy}
                  onClick={() => setConfirm(true)}
                >
                  <Eye size={15} />
                  {t("replyPanel.vision")}
                </Button>
              )
            ) : (
              <Button
                disabled={!selected.trim() || busy}
                className="flex items-center gap-2"
                onClick={() => void run("insert")}
              >
                {t("replyPanel.insert")}
                <CornerDownLeft size={15} />
              </Button>
            )}
          </>
        )}
      </footer>
    </main>
  );
}

function App() {
  const { t } = useTranslation();
  const [state, setState] = useState<ReplyState | null>(null);
  const [failed, setFailed] = useState(false);
  const sequence = useRef(0);
  async function refresh() {
    const seq = ++sequence.current;
    try {
      const next = await commands.replyState();
      if (seq === sequence.current) {
        setState(next);
        setFailed(false);
      }
    } catch {
      if (seq === sequence.current) setFailed(true);
    }
  }
  useEffect(() => {
    const subscription = listen("reply-updated", refresh);
    void subscription.then(refresh, refresh);
    return () => {
      void subscription.then(
        (unlisten) => unlisten(),
        () => {},
      );
    };
  }, []);
  if (failed)
    return <Button onClick={refresh}>{t("onboarding.migration.retry")}</Button>;
  return state ? (
    <ReplyPanel key={state.id} state={state} refresh={refresh} />
  ) : null;
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <App />,
);
