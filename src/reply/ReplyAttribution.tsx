import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ChevronDown,
  MessageSquareQuote,
  TriangleAlert,
  X,
} from "lucide-react";
import type { ReplyState } from "@/bindings";
import { Input } from "@/components/ui/Input";
import { Button } from "@/components/ui/Button";

export type AttributionAction = "as" | "to" | "profile";

interface AttributionProps {
  state: ReplyState;
  busy: boolean;
  change: (action: AttributionAction, text: string) => void;
}

// The shared settings dropdown has a 200px minimum width. Native menus
// fit three fields here and retain keyboard navigation in a narrow panel.
function Picker({
  label,
  value,
  onChange,
  children,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  children: React.ReactNode;
}) {
  return (
    <label className="min-w-0 space-y-1 text-small text-ink-2">
      <span className="block truncate" title={label}>
        {label}
      </span>
      <span className="relative block">
        <select
          className="block w-full cursor-pointer appearance-none truncate rounded-md border border-line-strong bg-wash py-1 ps-2 pe-6 text-small font-semibold text-text hover:border-logo-primary focus-visible:outline-logo-primary disabled:opacity-60"
          value={value}
          onChange={(event) => {
            event.currentTarget.blur();
            onChange(event.currentTarget.value);
          }}
        >
          {children}
        </select>
        <ChevronDown
          className="pointer-events-none absolute end-1.5 top-1/2 -translate-y-1/2"
          size={14}
        />
      </span>
    </label>
  );
}

export function ReplyAttribution({ state, busy, change }: AttributionProps) {
  const { t } = useTranslation();
  const [custom, setCustom] = useState<string | null>(null);
  const everyone = "@everyone";
  const automatic = t("settings.replyPreferences.auto");
  const recipient =
    state.reply_to === everyone ? t("replyPanel.everyone") : state.reply_to;
  const candidates = Array.from(
    new Set([state.reply_to, ...state.candidates]),
  ).filter((name) => name.trim() && name !== everyone);
  const targetValue = !state.manual_target
    ? ""
    : state.reply_to === everyone
      ? everyone
      : String(candidates.indexOf(state.reply_to));
  function update(action: AttributionAction, value: string) {
    setCustom(null);
    change(action, value);
  }
  return (
    <div className="space-y-2">
      <fieldset className="grid min-w-0 grid-cols-3 gap-2" disabled={busy}>
        <Picker
          label={t("replyPanel.profile")}
          value={state.profile_index?.toString() ?? ""}
          onChange={(value) => update("profile", value)}
        >
          <option value="">{t("replyPanel.global")}</option>
          {state.profile_names.map((name, index) => (
            <option key={index} value={index}>
              {name}
            </option>
          ))}
        </Picker>
        <Picker
          label={t("replyPanel.as")}
          value={state.reply_as}
          onChange={(value) => update("as", value)}
        >
          <option value="">{automatic}</option>
          {state.aliases.map((alias) => (
            <option key={alias} value={alias}>
              {alias}
            </option>
          ))}
        </Picker>
        <Picker
          label={t("replyPanel.to")}
          value={targetValue}
          onChange={(value) => {
            if (value === "custom")
              setCustom(state.reply_to === everyone ? "" : state.reply_to);
            else
              update(
                "to",
                value === "" || value === everyone
                  ? value
                  : candidates[Number(value)],
              );
          }}
        >
          <option value="">
            {!state.manual_target && recipient
              ? `${recipient} · ${automatic}`
              : automatic}
          </option>
          <option value={everyone}>{t("replyPanel.everyone")}</option>
          {candidates.map((name, index) => (
            <option key={name} value={index}>
              {name}
            </option>
          ))}
          <option value="custom">{t("replyPanel.customTarget")}</option>
        </Picker>
      </fieldset>
      {custom !== null && (
        <form
          className="flex gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            if (!busy && custom.trim()) update("to", custom.trim());
          }}
        >
          <Input
            autoFocus
            variant="compact"
            className="min-w-0 flex-1"
            dir="auto"
            aria-label={t("replyPanel.to")}
            placeholder={t("replyPanel.customTarget")}
            value={custom}
            onFocus={(event) => event.target.select()}
            onChange={(event) => setCustom(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && !event.nativeEvent.isComposing) {
                event.preventDefault();
                event.stopPropagation();
                setCustom(null);
              }
            }}
            disabled={busy}
          />
          <Button type="submit" size="sm" disabled={!custom.trim() || busy}>
            {t("replyPanel.regenerate")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            aria-label={t("tray.cancel")}
            onClick={() => setCustom(null)}
          >
            <X size={15} />
          </Button>
        </form>
      )}
      {state.target_message && (
        <blockquote className="flex items-start gap-2 rounded-control bg-wash px-3 py-2 text-small text-ink-2">
          <MessageSquareQuote size={15} className="mt-0.5 shrink-0 text-plum" />
          <span
            dir="auto"
            title={state.target_message}
            className="line-clamp-2 select-text break-words"
          >
            {state.target_message}
          </span>
        </blockquote>
      )}
      {state.uncertain && (
        <p
          role="status"
          className="flex items-center gap-2 rounded-control bg-warning-wash px-3 py-2 text-label"
        >
          <TriangleAlert size={15} className="shrink-0 text-warning" />
          {t("replyPanel.uncertain")}
        </p>
      )}
    </div>
  );
}
