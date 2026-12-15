import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

type Stage = "capture" | "primary" | "fallback" | "vision";
type Progress = { stage: Stage; started: number };

// Subscribe before the first request. Progress can arrive while a webview
// is still awaiting settings or fetching the panel's latest busy state.
export function useReplyProgress() {
  const [progress, setProgress] = useState<Progress | null>(null);
  const resetProgress = useCallback(() => setProgress(null), []);
  const { t } = useTranslation();

  useEffect(() => {
    const subscription = listen<Stage>(
      "reply-progress",
      ({ payload: stage }) => {
        const now = performance.now();
        setProgress((previous) => ({
          stage,
          started: stage === "capture" ? now : (previous?.started ?? now),
        }));
      },
    );
    return () => {
      void subscription.then((unlisten) => unlisten());
    };
  }, []);

  return {
    resetProgress,
    progress: progress && {
      label: t(`overlay.replyProgress.${progress.stage}`),
      started: progress.started,
    },
  };
}

// Only mounted during processing. Keep ticking out of the parent components
// and use a monotonic clock so background timer throttling cannot add drift.
export function ReplyElapsed({ started }: { started: number }) {
  const { i18n } = useTranslation();
  const [now, setNow] = useState(() => performance.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(performance.now()), 1000);
    return () => clearInterval(timer);
  }, [started]);
  const seconds = Math.max(0, Math.floor((now - started) / 1000));
  return (
    <span role="timer">
      {new Intl.NumberFormat(i18n.language, {
        style: "unit",
        unit: "second",
        unitDisplay: "narrow",
      }).format(seconds)}
    </span>
  );
}
