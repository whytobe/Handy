import React from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown } from "lucide-react";
import type { SmartReplySettings as Preferences } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { Dropdown, SettingsGroup, Textarea } from "@/components/ui";
import { Input } from "@/components/ui/Input";
import { Alert } from "@/components/ui/Alert";
import { Switch } from "@/components/ui/Switch";
import { ShortcutInput } from "../ShortcutInput";

const modes = ["instant", "preview", "choices"] as const;
const choices = {
  suggest_mode: modes,
  guided_mode: modes,
  tone: ["auto", "casual", "friendly", "professional"],
  length: ["very_short", "short", "normal", "detailed"],
  language: ["auto", "thai", "english"],
  emoji: ["auto", "never", "occasionally"],
  greeting: ["auto", "always", "never"],
} as const satisfies {
  [K in Exclude<
    keyof Preferences,
    "identity" | "instructions" | "avoid_commitments"
  >]: readonly Preferences[K][];
};

export const SmartReplySettings: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const prefs = getSetting("smart_reply");
  const busy = isUpdating("smart_reply");

  if (!prefs) return null;

  const save = (patch: Partial<Preferences>) =>
    void updateSetting("smart_reply", { ...prefs, ...patch });
  const label = (key: string) => t(`settings.replyPreferences.${key}`);

  const dropdown = (field: keyof typeof choices) => (
    <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2 min-h-12">
      <span className="text-sm font-medium">{label(field)}</span>
      <Dropdown
        options={choices[field].map((value) => ({
          value,
          label: label(value),
        }))}
        menuClassName="right-0 w-60 max-w-[calc(100vw-2rem)]"
        selectedValue={prefs[field]}
        onSelect={(value) => save({ [field]: value })}
        disabled={busy}
      />
    </div>
  );

  return (
    <SettingsGroup>
      <ShortcutInput
        shortcutId="smart_reply"
        descriptionMode="inline"
        grouped
      />
      {dropdown("suggest_mode")}
      {dropdown("guided_mode")}
      <details className="group">
        <summary className="flex cursor-pointer items-center justify-between px-4 py-3 text-sm font-medium hover:bg-wash">
          {label("style")}
          <ChevronDown className="size-4 group-open:rotate-180" />
        </summary>
        <div className="divide-y divide-line border-t border-line">
          {dropdown("tone")}
          {dropdown("length")}
          {dropdown("language")}
          {dropdown("emoji")}
          {dropdown("greeting")}
          <div className="flex items-center justify-between gap-3 px-4 py-3">
            <span className="text-sm font-medium">
              {label("avoid_commitments")}
            </span>
            <Switch
              ariaLabel={label("avoid_commitments")}
              checked={prefs.avoid_commitments}
              onChange={(avoid_commitments) => save({ avoid_commitments })}
              disabled={busy}
            />
          </div>
          <div className="px-4 py-3 space-y-3">
            <p className="text-xs text-ink-3">{label("privacy")}</p>
            <label className="block space-y-1.5 text-sm font-medium">
              <span>{label("identity")}</span>
              <Input
                key={prefs.identity}
                className="w-full"
                defaultValue={prefs.identity}
                onBlur={(event) => {
                  const identity = event.target.value.trim();
                  if (identity !== prefs.identity) save({ identity });
                }}
              />
            </label>
            <label className="block space-y-1.5 text-sm font-medium">
              <span>{label("instructions")}</span>
              <Textarea
                key={prefs.instructions}
                className="w-full"
                defaultValue={prefs.instructions}
                onBlur={(event) => {
                  const instructions = event.target.value.trim();
                  if (instructions !== prefs.instructions)
                    save({ instructions });
                }}
              />
            </label>
          </div>
        </div>
      </details>
      <Alert variant="info" contained>
        {t("settings.general.shortcut.bindings.smart_reply.context")}
      </Alert>
    </SettingsGroup>
  );
};
