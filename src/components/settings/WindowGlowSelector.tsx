import React from "react";
import { useTranslation } from "react-i18next";
import { Dropdown, type DropdownOption } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";
import { useSettings } from "../../hooks/useSettings";
import { useOsType } from "../../hooks/useOsType";
import type { WindowGlowMode } from "@/bindings";

interface WindowGlowSelectorProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const WindowGlowSelector: React.FC<WindowGlowSelectorProps> = React.memo(
  ({ descriptionMode = "tooltip", grouped = false }) => {
    const { t } = useTranslation();
    const osType = useOsType();
    const { getSetting, updateSetting, isUpdating } = useSettings();

    if (osType !== "macos") {
      return null;
    }

    const mode = getSetting("window_glow_mode") ?? "always";

    const modeOptions: DropdownOption[] = [
      {
        value: "always",
        label: t("settings.windowGlow.modes.always.label"),
        description: t("settings.windowGlow.modes.always.description"),
      },
      {
        value: "window_context_only",
        label: t("settings.windowGlow.modes.window_context_only.label"),
        description: t(
          "settings.windowGlow.modes.window_context_only.description",
        ),
      },
      {
        value: "off",
        label: t("settings.windowGlow.modes.off.label"),
        description: t("settings.windowGlow.modes.off.description"),
      },
    ];

    return (
      <SettingContainer
        title={t("settings.windowGlow.title")}
        description={t("settings.windowGlow.description")}
        descriptionMode={descriptionMode}
        grouped={grouped}
      >
        <Dropdown
          options={modeOptions}
          menuClassName="right-0 w-80 max-w-[calc(100vw-2rem)]"
          selectedValue={mode}
          onSelect={(value) =>
            void updateSetting("window_glow_mode", value as WindowGlowMode)
          }
          disabled={isUpdating("window_glow_mode")}
        />
      </SettingContainer>
    );
  },
);
