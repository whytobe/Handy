import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { RefreshCcw, TriangleAlert, X } from "lucide-react";
import { commands, type WindowContextMode } from "@/bindings";
import { useOsType } from "@/hooks/useOsType";
import { useSettings } from "@/hooks/useSettings";
import { isComposingKeyEvent } from "@/lib/utils/keyboard";
import { notify } from "@/stores/noticeStore";
import {
  Dropdown,
  SettingContainer,
  SettingsGroup,
  ToggleSwitch,
} from "@/components/ui";
import { Alert } from "@/components/ui/Alert";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { ResetButton } from "@/components/ui/ResetButton";
import { WindowGlowSelector } from "./WindowGlowSelector";

export const WindowContextSettings: React.FC = React.memo(() => {
  const { t } = useTranslation();
  const osType = useOsType();
  const { getSetting, updateSetting, isUpdating } = useSettings();

  const mode = (getSetting("window_context_mode") ??
    "off") as WindowContextMode;
  const forPostProcess = getSetting("window_context_for_post_process") ?? true;
  const forTransform = getSetting("window_context_for_transform") ?? true;
  const excludedApps = getSetting("window_context_excluded_apps") ?? [];

  const [newExcludedApp, setNewExcludedApp] = useState("");
  const [hasScreenRecording, setHasScreenRecording] = useState<boolean | null>(
    null,
  );
  const [isCheckingPermission, setIsCheckingPermission] = useState(false);

  const needsScreenRecording =
    osType === "macos" && (mode === "ocr" || mode === "vision");

  const refreshScreenRecordingPermission = useCallback(async () => {
    if (osType !== "macos") return;
    setIsCheckingPermission(true);
    try {
      const granted = await commands.checkScreenRecordingPermission();
      setHasScreenRecording(granted);
    } catch (error) {
      console.error("Failed to check Screen Recording permission:", error);
    } finally {
      setIsCheckingPermission(false);
    }
  }, [osType]);

  useEffect(() => {
    if (!needsScreenRecording) return;
    void refreshScreenRecordingPermission();

    const handleFocus = () => {
      void refreshScreenRecordingPermission();
    };
    window.addEventListener("focus", handleFocus);
    return () => {
      window.removeEventListener("focus", handleFocus);
    };
  }, [needsScreenRecording, refreshScreenRecordingPermission]);

  const handleRequestScreenRecording = async () => {
    try {
      const granted = await commands.requestScreenRecordingPermission();
      setHasScreenRecording(granted);
      if (!granted) {
        await refreshScreenRecordingPermission();
      }
    } catch (error) {
      console.error("Failed to request Screen Recording permission:", error);
    }
  };

  const handleOpenScreenRecordingSettings = async () => {
    try {
      await commands.openScreenRecordingPrivacySettings();
    } catch (error) {
      console.error("Failed to open Screen Recording settings:", error);
    }
  };

  const trimmedApp = newExcludedApp.trim();

  const handleAddExcludedApp = () => {
    if (!trimmedApp) return;
    if (
      excludedApps.some(
        (existing) => existing.toLowerCase() === trimmedApp.toLowerCase(),
      )
    ) {
      notify({
        title: t("settings.windowContext.excludedApps.duplicate", {
          app: trimmedApp,
        }),
      });
      return;
    }
    void updateSetting("window_context_excluded_apps", [
      ...excludedApps,
      trimmedApp,
    ]);
    setNewExcludedApp("");
  };

  const handleRemoveExcludedApp = (appToRemove: string) => {
    void updateSetting(
      "window_context_excluded_apps",
      excludedApps.filter((app) => app !== appToRemove),
    );
  };

  const handleExcludedKeyDown = (e: React.KeyboardEvent) => {
    if (isComposingKeyEvent(e.nativeEvent)) return;
    if (e.key === "Enter") {
      e.preventDefault();
      handleAddExcludedApp();
    }
  };

  const modeOptions = [
    {
      value: "off",
      label: t("settings.windowContext.mode.options.off"),
      description: t("settings.windowContext.mode.descriptions.off"),
    },
    {
      value: "accessibility",
      label: t("settings.windowContext.mode.options.accessibility"),
      description: t("settings.windowContext.mode.descriptions.accessibility"),
    },
    {
      value: "ocr",
      label: t("settings.windowContext.mode.options.ocr"),
      description: t("settings.windowContext.mode.descriptions.ocr"),
    },
    {
      value: "vision",
      label: t("settings.windowContext.mode.options.vision"),
      description: t("settings.windowContext.mode.descriptions.vision"),
    },
  ];

  return (
    <SettingsGroup title={t("settings.windowContext.title")}>
      {osType !== "macos" && osType !== "unknown" && (
        <Alert variant="info" contained>
          {t("settings.windowContext.macosOnlyNotice")}
        </Alert>
      )}

      <Alert variant="info" contained>
        {t("settings.windowContext.sharedNote")}
      </Alert>

      <SettingContainer
        title={t("settings.windowContext.mode.title")}
        description={t("settings.windowContext.mode.description")}
        descriptionMode="tooltip"
        grouped={true}
      >
        <Dropdown
          options={modeOptions}
          menuClassName="right-0 w-80 max-w-[calc(100vw-2rem)]"
          selectedValue={mode}
          onSelect={(value) =>
            void updateSetting(
              "window_context_mode",
              value as WindowContextMode,
            )
          }
          disabled={isUpdating("window_context_mode")}
        />
      </SettingContainer>
      <WindowGlowSelector descriptionMode="tooltip" grouped={true} />

      {needsScreenRecording && hasScreenRecording === false && (
        <div className="bg-warning-wash px-4 py-3 space-y-2.5">
          <div className="flex items-start gap-3">
            <TriangleAlert className="w-5 h-5 shrink-0 mt-0.5 text-warning" />
            <p className="text-sm text-warning">
              {t("settings.windowContext.permission.missing")}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2 ps-8">
            <Button
              type="button"
              variant="warning"
              size="sm"
              onClick={() => void handleRequestScreenRecording()}
            >
              {t("settings.windowContext.permission.grant")}
            </Button>
            <Button
              type="button"
              variant="warning"
              size="sm"
              onClick={() => void handleOpenScreenRecordingSettings()}
            >
              {t("settings.windowContext.permission.openSettings")}
            </Button>
            <ResetButton
              onClick={() => void refreshScreenRecordingPermission()}
              disabled={isCheckingPermission}
              ariaLabel={t("settings.windowContext.permission.recheck")}
              className="flex h-7 w-7 items-center justify-center"
            >
              <RefreshCcw
                className={`h-3.5 w-3.5 ${isCheckingPermission ? "animate-spin" : ""}`}
              />
            </ResetButton>
          </div>
        </div>
      )}

      {mode !== "off" && (
        <>
          <ToggleSwitch
            checked={forPostProcess}
            onChange={(enabled) =>
              void updateSetting("window_context_for_post_process", enabled)
            }
            isUpdating={isUpdating("window_context_for_post_process")}
            label={t("settings.windowContext.forPostProcess.label")}
            description={t("settings.windowContext.forPostProcess.description")}
            descriptionMode="tooltip"
            grouped={true}
          />

          <ToggleSwitch
            checked={forTransform}
            onChange={(enabled) =>
              void updateSetting("window_context_for_transform", enabled)
            }
            isUpdating={isUpdating("window_context_for_transform")}
            label={t("settings.windowContext.forTransform.label")}
            description={t("settings.windowContext.forTransform.description")}
            descriptionMode="tooltip"
            grouped={true}
          />

          <SettingContainer
            title={t("settings.windowContext.excludedApps.title")}
            description={t("settings.windowContext.excludedApps.description")}
            descriptionMode="tooltip"
            grouped={true}
          >
            <div className="flex items-center gap-2">
              <Input
                type="text"
                className="max-w-52"
                value={newExcludedApp}
                onChange={(e) => setNewExcludedApp(e.target.value)}
                onKeyDown={handleExcludedKeyDown}
                placeholder={t(
                  "settings.windowContext.excludedApps.placeholder",
                )}
                variant="compact"
                disabled={isUpdating("window_context_excluded_apps")}
              />
              <Button
                type="button"
                onClick={handleAddExcludedApp}
                disabled={
                  !trimmedApp || isUpdating("window_context_excluded_apps")
                }
                variant="primary"
                size="md"
              >
                {t("settings.windowContext.excludedApps.add")}
              </Button>
            </div>
          </SettingContainer>

          {excludedApps.length > 0 && (
            <div className="px-4 p-2 flex flex-wrap gap-1.5">
              {excludedApps.map((app) => (
                <Button
                  key={app}
                  type="button"
                  onClick={() => handleRemoveExcludedApp(app)}
                  disabled={isUpdating("window_context_excluded_apps")}
                  variant="secondary"
                  size="sm"
                  className="inline-flex items-center gap-1 cursor-pointer"
                  aria-label={t("settings.windowContext.excludedApps.remove", {
                    app,
                  })}
                >
                  <span>{app}</span>
                  <X className="w-3 h-3" />
                </Button>
              ))}
            </div>
          )}
        </>
      )}
    </SettingsGroup>
  );
});

WindowContextSettings.displayName = "WindowContextSettings";
