import React from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Pencil, Plus } from "lucide-react";
import {
  commands,
  type AppInfo,
  type ReplyProfile,
  type SmartReplySettings as Preferences,
} from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { Dropdown, SettingsGroup, Textarea } from "@/components/ui";
import { Button } from "@/components/ui/Button";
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
    | "identity"
    | "instructions"
    | "avoid_commitments"
    | "auto_vision"
    | "fallback_model"
    | "fallback_provider_id"
    | "profiles"
    | "background"
    | "role"
  >]: readonly Preferences[K][];
};

export const SmartReplySettings: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const prefs = getSetting("smart_reply");
  const providerId = getSetting("post_process_provider_id");
  const captureMode = getSetting("window_context_mode");
  const busy = isUpdating("smart_reply");

  if (!prefs) return null;

  const fallback =
    prefs.fallback_provider_id === providerId ? prefs.fallback_model : "";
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
      {providerId && providerId !== "apple_intelligence" && (
        <div className="space-y-1.5 px-4 py-3">
          <label className="block space-y-1.5 text-sm font-medium">
            <span>{label("fallback_model")}</span>
            <Input
              key={JSON.stringify([providerId, fallback])}
              className="w-full"
              defaultValue={fallback}
              disabled={busy}
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              aria-describedby="reply-fallback-hint"
              onBlur={(event) => {
                const model = event.currentTarget.value.trim();
                if (model !== fallback) {
                  save({
                    fallback_model: model,
                    fallback_provider_id: model ? providerId : "",
                  });
                }
              }}
            />
          </label>
          <p id="reply-fallback-hint" className="text-xs text-ink-3">
            {label("fallbackHint")}
          </p>
        </div>
      )}
      {captureMode === "ocr" &&
        providerId &&
        providerId !== "apple_intelligence" && (
          <div className="flex items-center justify-between gap-3 px-4 py-3">
            <div className="space-y-1.5">
              <p id="reply-auto-vision" className="text-sm font-medium">
                {label("auto_vision")}
              </p>
              <p id="reply-auto-vision-hint" className="text-xs text-ink-3">
                {label("autoVisionHint")}
              </p>
            </div>
            <Switch
              ariaLabelledBy="reply-auto-vision reply-auto-vision-hint"
              checked={prefs.auto_vision}
              onChange={(auto_vision) => save({ auto_vision })}
              disabled={busy}
            />
          </div>
        )}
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
            {(["identity", "role", "background", "instructions"] as const).map(
              (field) => {
                const Control =
                  field === "role" || field === "identity" ? Input : Textarea;
                return (
                  <label
                    className="block space-y-1.5 text-sm font-medium"
                    key={field}
                  >
                    <span>{label(field)}</span>
                    <Control
                      key={prefs[field]}
                      className="w-full"
                      defaultValue={prefs[field]}
                      onBlur={(event) => {
                        const value = event.target.value.trim();
                        if (value !== prefs[field]) save({ [field]: value });
                      }}
                    />
                  </label>
                );
              },
            )}
          </div>
        </div>
      </details>
      <ContextProfiles
        profiles={prefs.profiles}
        busy={busy}
        onSave={(profiles) => save({ profiles })}
      />
      <Alert variant="info" contained>
        {t("settings.general.shortcut.bindings.smart_reply.context")}
      </Alert>
    </SettingsGroup>
  );
};

const blankProfile: ReplyProfile = {
  name: "",
  bundle_id: "",
  window_title: "",
  chat_names: [],
  participants: [],
  keywords: [],
  remembered_chats: [],
  identity: "",
  role: "",
  background: "",
  contacts: "",
  instructions: "",
};

type ListRule = "chat_names" | "participants" | "keywords";

function normalizeRules(lines: string[]) {
  const seen = new Set<string>();
  return lines
    .map((line) => line.trim())
    .filter((line) => {
      const key = line.toLowerCase();
      if (!key || seen.has(key)) return false;
      seen.add(key);
      return true;
    });
}

function ContextProfiles({
  profiles,
  onSave,
  busy,
}: {
  profiles: ReplyProfile[];
  onSave: (profiles: ReplyProfile[]) => void;
  busy: boolean;
}) {
  const { t } = useTranslation();
  const label = (key: string) => t(`settings.replyPreferences.${key}`);
  const [editing, setEditing] = React.useState<number | null>(null);
  const [draft, setDraft] = React.useState<ReplyProfile>(blankProfile);
  const [apps, setApps] = React.useState<AppInfo[]>([]);
  const [deleting, setDeleting] = React.useState(false);
  // The reply panel may remember or forget a chat while this editor is open.
  const originalChats = React.useRef<ReplyProfile["remembered_chats"]>([]);
  function edit(index: number) {
    originalChats.current = profiles[index]?.remembered_chats ?? [];
    setDraft(profiles[index] ?? blankProfile);
    setEditing(index);
    setDeleting(false);
    void commands
      .getRunningApplications()
      .then((list) => setApps(list.filter((app) => app.bundle_id)))
      .catch(() => setApps([]));
  }
  function save() {
    if (editing === null) return;
    const updated = [...profiles];
    if (deleting) updated.splice(editing, 1);
    else
      updated[editing] = {
        ...draft,
        remembered_chats: (profiles[editing]?.remembered_chats ?? []).filter(
          (chat) => {
            const same = (other: typeof chat) =>
              other.bundle_id === chat.bundle_id &&
              other.header === chat.header;
            return (
              !originalChats.current.some(same) ||
              draft.remembered_chats.some(same)
            );
          },
        ),
        name: draft.name.trim(),
        bundle_id: draft.bundle_id.trim(),
        window_title: draft.window_title.trim(),
        chat_names: normalizeRules(draft.chat_names),
        participants: normalizeRules(draft.participants),
        keywords: normalizeRules(draft.keywords),
      };
    onSave(updated);
    setEditing(null);
  }
  function listRule(key: ListRule) {
    return (
      <label className="block space-y-1.5 text-sm font-medium">
        <span>{label(key)}</span>
        <Textarea
          variant="compact"
          className="w-full"
          value={draft[key].join("\n")}
          onChange={(e) =>
            setDraft({ ...draft, [key]: e.target.value.split("\n") })
          }
        />
      </label>
    );
  }
  function field(
    key: Exclude<keyof ReplyProfile, ListRule | "remembered_chats">,
    multiline = false,
  ) {
    return (
      <label className="block space-y-1.5 text-sm font-medium">
        <span>{label(key)}</span>
        {multiline ? (
          <Textarea
            variant="compact"
            className="w-full"
            value={draft[key]}
            onChange={(e) => setDraft({ ...draft, [key]: e.target.value })}
          />
        ) : (
          <Input
            className="w-full"
            value={draft[key]}
            onChange={(e) => setDraft({ ...draft, [key]: e.target.value })}
          />
        )}
      </label>
    );
  }
  const valid =
    !!draft.name.trim() &&
    (!!draft.bundle_id.trim() || !draft.window_title.trim()) &&
    !profiles.some(
      (profile, index) =>
        index !== editing &&
        profile.name.trim().toLowerCase() === draft.name.trim().toLowerCase(),
    );
  return (
    <details className="group">
      <summary className="flex cursor-pointer items-center justify-between px-4 py-3 text-sm font-medium hover:bg-wash">
        {label("profiles")}
        <ChevronDown className="size-4 group-open:rotate-180" />
      </summary>
      <div className="px-4 py-3 space-y-3 border-t border-line">
        <p className="text-xs text-ink-3">{label("profileHint")}</p>
        {editing === null ? (
          <>
            {profiles.map((profile, index) => (
              <Button
                key={index}
                variant="outline"
                className="flex w-full items-center justify-between gap-3 text-start"
                onClick={() => edit(index)}
                disabled={busy}
              >
                <span className="max-w-[45%] shrink-0 truncate">
                  {profile.name}
                </span>
                <span className="ms-auto truncate text-xs text-ink-3">
                  {[
                    profile.bundle_id,
                    profile.window_title,
                    ...profile.chat_names,
                    ...profile.remembered_chats.map((chat) => chat.header),
                    ...profile.participants,
                    ...profile.keywords,
                  ]
                    .filter(Boolean)
                    .join(" · ") || label("manual")}
                </span>
                <Pencil className="size-4 shrink-0" />
              </Button>
            ))}
            <Button
              variant="secondary"
              size="sm"
              className="flex items-center gap-1.5"
              disabled={busy}
              onClick={() => edit(profiles.length)}
            >
              <Plus className="size-4" />
              {label("profiles")}
            </Button>
          </>
        ) : (
          <>
            {deleting ? (
              <p className="text-sm font-medium">
                {t("settings.replyPreferences.removeProfile", {
                  name: profiles[editing].name,
                })}
              </p>
            ) : (
              <>
                {field("name")}
                <p className="text-xs text-ink-3">{label("rulesHint")}</p>
                {listRule("chat_names")}
                <div className="grid gap-3 sm:grid-cols-2">
                  {listRule("participants")}
                  {listRule("keywords")}
                </div>
                {draft.remembered_chats.length > 0 && (
                  <section className="space-y-1.5">
                    <h4 className="text-sm font-medium">
                      {label("remembered_chats")}
                    </h4>
                    {draft.remembered_chats.map((chat, index) => (
                      <div
                        key={index}
                        className="flex items-center justify-between gap-2"
                      >
                        <div className="min-w-0 break-words text-sm">
                          {chat.header}
                          <p className="text-xs text-ink-3">{chat.bundle_id}</p>
                        </div>
                        <Button
                          variant="danger-ghost"
                          size="sm"
                          disabled={busy}
                          onClick={() =>
                            setDraft({
                              ...draft,
                              remembered_chats: draft.remembered_chats.filter(
                                (_, i) => i !== index,
                              ),
                            })
                          }
                        >
                          {t("common.delete")}
                        </Button>
                      </div>
                    ))}
                  </section>
                )}
                {apps.length > 0 && (
                  <Dropdown
                    options={apps.map((app) => ({
                      value: app.bundle_id,
                      label: app.name,
                      description: app.bundle_id,
                    }))}
                    selectedValue={draft.bundle_id || null}
                    onSelect={(value) =>
                      setDraft({ ...draft, bundle_id: value })
                    }
                    placeholder={t(
                      "settings.transform.appRules.pickRunningAppPlaceholder",
                    )}
                    className="w-full"
                    menuClassName="w-full"
                  />
                )}
                <div className="grid gap-3 sm:grid-cols-2">
                  {field("bundle_id")}
                  {field("window_title")}
                </div>
                <div className="grid gap-3 sm:grid-cols-2">
                  {field("identity")}
                  {field("role")}
                </div>
                {field("background", true)}
                {field("contacts", true)}
                {field("instructions", true)}
                <p className="text-xs text-ink-3">{label("privacy")}</p>
              </>
            )}
            <div className="flex items-center gap-2">
              {!deleting && profiles[editing] && (
                <Button
                  variant="danger-ghost"
                  size="sm"
                  disabled={busy}
                  onClick={() => setDeleting(true)}
                >
                  {t("common.delete")}
                </Button>
              )}
              <Button
                variant="ghost"
                size="sm"
                className="ms-auto"
                onClick={() =>
                  deleting ? setDeleting(false) : setEditing(null)
                }
              >
                {t("tray.cancel")}
              </Button>
              <Button
                variant={deleting ? "danger" : "primary"}
                size="sm"
                disabled={busy || (!deleting && !valid)}
                onClick={save}
              >
                {deleting
                  ? t("common.delete")
                  : t("settings.models.sidecars.save")}
              </Button>
            </div>
          </>
        )}
      </div>
    </details>
  );
}
