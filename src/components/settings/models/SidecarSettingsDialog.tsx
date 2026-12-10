import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type PoopeyAsrWeights,
  type SidecarSettings,
  type VisaiMode,
} from "@/bindings";
import { Button } from "@/components/ui/Button";
import { Dialog } from "@/components/ui/Dialog";
import { Dropdown, type DropdownOption } from "@/components/ui/Dropdown";
import { Input } from "@/components/ui/Input";
import { SettingContainer } from "@/components/ui/SettingContainer";
import { SettingsGroup } from "@/components/ui/SettingsGroup";
import { ToggleSwitch } from "@/components/ui/ToggleSwitch";
import { useModelStore } from "@/stores/modelStore";
import { useSettingsStore } from "@/stores/settingsStore";

const DEFAULT_SIDECAR_SETTINGS: SidecarSettings = {
  paxa_poopeyasr: { endpoint_url: "", api_key: "" },
  paxa_poopeyasr_weights: "int_8",
  visai_openspeech: { endpoint_url: "", api_key: "" },
  visai_mode: "decoder_greedy",
  visai_itn: false,
  visai_pnc: false,
  hf_token: "",
};

const cloneSidecarSettings = (
  src?: SidecarSettings | null,
): SidecarSettings => {
  const s = src ?? DEFAULT_SIDECAR_SETTINGS;
  return {
    paxa_poopeyasr: { ...s.paxa_poopeyasr },
    paxa_poopeyasr_weights: s.paxa_poopeyasr_weights,
    visai_openspeech: { ...s.visai_openspeech },
    visai_mode: s.visai_mode,
    visai_itn: s.visai_itn,
    visai_pnc: s.visai_pnc,
    hf_token: s.hf_token,
  };
};

interface SidecarSettingsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export const SidecarSettingsDialog: React.FC<SidecarSettingsDialogProps> = ({
  open,
  onOpenChange,
}) => {
  const { t } = useTranslation();
  const saved = useSettingsStore((s) => s.settings?.sidecar_settings);
  const refreshSettings = useSettingsStore((s) => s.refreshSettings);
  const loadModels = useModelStore((s) => s.loadModels);

  const [draft, setDraft] = useState<SidecarSettings>(() =>
    cloneSidecarSettings(saved),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setDraft(cloneSidecarSettings(saved));
      setError(null);
    }
  }, [open, saved]);

  const weightOptions: DropdownOption[] = [
    { value: "int_8", label: t("settings.models.sidecars.weightsInt8") },
    { value: "bf_16", label: t("settings.models.sidecars.weightsBf16") },
    { value: "fp_32", label: t("settings.models.sidecars.weightsFp32") },
  ];

  const visaiModeOptions: DropdownOption[] = [
    {
      value: "decoder_greedy",
      label: t("settings.models.sidecars.modeDecoderGreedy"),
    },
    { value: "ctc", label: t("settings.models.sidecars.modeCtc") },
    {
      value: "decoder_beam",
      label: t("settings.models.sidecars.modeDecoderBeam"),
    },
  ];

  const isCtc = draft.visai_mode === "ctc";

  const handleSave = async () => {
    setSaving(true);
    setError(null);
    try {
      const result = await commands.changeSidecarSettings(draft);
      if (result.status !== "ok") {
        setError(result.error || t("settings.models.sidecars.saveFailed"));
        return;
      }
      await Promise.all([refreshSettings(), loadModels()]);
      onOpenChange(false);
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : t("settings.models.sidecars.saveFailed"),
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("settings.models.sidecars.title")}
      description={t("settings.models.sidecars.description")}
      closeLabel={t("settings.models.sidecars.close")}
      className="max-w-xl"
      footer={
        <>
          <Button
            variant="secondary"
            size="md"
            onClick={() => onOpenChange(false)}
            disabled={saving}
          >
            {t("settings.models.sidecars.cancel")}
          </Button>
          <Button
            variant="primary"
            size="md"
            onClick={handleSave}
            disabled={saving}
          >
            {saving
              ? t("settings.models.sidecars.saving")
              : t("settings.models.sidecars.save")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {error && (
          <div className="rounded-md border border-error/40 bg-error-wash px-3 py-2 text-xs text-error">
            {error}
          </div>
        )}

        <SettingsGroup title={t("settings.models.sidecars.poopeyGroup")}>
          <SettingContainer
            title={t("settings.models.sidecars.poopeyWeights")}
            description={t("settings.models.sidecars.poopeyWeightsDesc")}
            grouped
          >
            <Dropdown
              options={weightOptions}
              selectedValue={draft.paxa_poopeyasr_weights}
              onSelect={(value) =>
                setDraft((d) => ({
                  ...d,
                  paxa_poopeyasr_weights: value as PoopeyAsrWeights,
                }))
              }
            />
          </SettingContainer>
          <SettingContainer
            title={t("settings.models.sidecars.endpointUrl")}
            description={t("settings.models.sidecars.endpointUrlDesc")}
            grouped
            grow
          >
            <Input
              variant="compact"
              className="w-full"
              placeholder={t("settings.models.sidecars.endpointPlaceholder")}
              value={draft.paxa_poopeyasr.endpoint_url}
              onChange={(e) =>
                setDraft((d) => ({
                  ...d,
                  paxa_poopeyasr: {
                    ...d.paxa_poopeyasr,
                    endpoint_url: e.target.value,
                  },
                }))
              }
            />
          </SettingContainer>
          <SettingContainer
            title={t("settings.models.sidecars.apiKey")}
            description={t("settings.models.sidecars.apiKeyDesc")}
            grouped
            grow
          >
            <Input
              type="password"
              variant="compact"
              className="w-full"
              placeholder={t("settings.models.sidecars.apiKeyPlaceholder")}
              value={draft.paxa_poopeyasr.api_key}
              onChange={(e) =>
                setDraft((d) => ({
                  ...d,
                  paxa_poopeyasr: {
                    ...d.paxa_poopeyasr,
                    api_key: e.target.value,
                  },
                }))
              }
            />
          </SettingContainer>
        </SettingsGroup>

        <SettingsGroup title={t("settings.models.sidecars.visaiGroup")}>
          <SettingContainer
            title={t("settings.models.sidecars.visaiMode")}
            description={t("settings.models.sidecars.visaiModeDesc")}
            grouped
          >
            <Dropdown
              options={visaiModeOptions}
              selectedValue={draft.visai_mode}
              onSelect={(value) =>
                setDraft((d) => ({
                  ...d,
                  visai_mode: value as VisaiMode,
                }))
              }
            />
          </SettingContainer>
          <ToggleSwitch
            label={t("settings.models.sidecars.visaiPnc")}
            description={t("settings.models.sidecars.visaiPncDesc")}
            checked={draft.visai_pnc}
            disabled={isCtc}
            grouped
            onChange={(checked) =>
              setDraft((d) => ({ ...d, visai_pnc: checked }))
            }
          />
          <ToggleSwitch
            label={t("settings.models.sidecars.visaiItn")}
            description={t("settings.models.sidecars.visaiItnDesc")}
            checked={draft.visai_itn}
            disabled={isCtc}
            grouped
            onChange={(checked) =>
              setDraft((d) => ({ ...d, visai_itn: checked }))
            }
          />
          <SettingContainer
            title={t("settings.models.sidecars.endpointUrl")}
            description={t("settings.models.sidecars.endpointUrlDesc")}
            grouped
            grow
          >
            <Input
              variant="compact"
              className="w-full"
              placeholder={t("settings.models.sidecars.endpointPlaceholder")}
              value={draft.visai_openspeech.endpoint_url}
              onChange={(e) =>
                setDraft((d) => ({
                  ...d,
                  visai_openspeech: {
                    ...d.visai_openspeech,
                    endpoint_url: e.target.value,
                  },
                }))
              }
            />
          </SettingContainer>
          <SettingContainer
            title={t("settings.models.sidecars.apiKey")}
            description={t("settings.models.sidecars.apiKeyDesc")}
            grouped
            grow
          >
            <Input
              type="password"
              variant="compact"
              className="w-full"
              placeholder={t("settings.models.sidecars.apiKeyPlaceholder")}
              value={draft.visai_openspeech.api_key}
              onChange={(e) =>
                setDraft((d) => ({
                  ...d,
                  visai_openspeech: {
                    ...d.visai_openspeech,
                    api_key: e.target.value,
                  },
                }))
              }
            />
          </SettingContainer>
        </SettingsGroup>

        <SettingsGroup title={t("settings.models.sidecars.hfGroup")}>
          <SettingContainer
            title={t("settings.models.sidecars.hfToken")}
            description={t("settings.models.sidecars.hfTokenDesc")}
            grouped
            grow
          >
            <Input
              type="password"
              variant="compact"
              className="w-full"
              placeholder={t("settings.models.sidecars.hfTokenPlaceholder")}
              value={draft.hf_token}
              onChange={(e) =>
                setDraft((d) => ({ ...d, hf_token: e.target.value }))
              }
            />
          </SettingContainer>
        </SettingsGroup>
      </div>
    </Dialog>
  );
};
