import React, { useCallback, useEffect, useRef, useState } from "react";
import { Volume2, VolumeX } from "lucide-react";
import { toAssetUrl } from "../../lib/assets";
import type { PetPackDto, PetSpriteSheetRow } from "../../lib/types";
import type { PetEmotion, PetMotion } from "../../stores/petStore";

export interface SpriteSheetPetProps {
  character: PetPackDto;
  emotion: PetEmotion;
  motion: PetMotion;
  onPatHead?: () => void;
  onPokeCheek?: () => void;
}

export function resolveSpriteSheetRow(
  character: PetPackDto,
  emotion: PetEmotion,
): PetSpriteSheetRow {
  const states = character.manifest.spritesheet?.states;
  return states?.[emotion] ?? states?.idle ?? { row: 0, frames: 1 };
}

/**
 * Renders a grid-based animated sprite-sheet character pack (such as community Codex / DSH 8x9
 * sprite sheets) with exact per-row frame stepping, optional hologram/float effects, and optional
 * local completion audio playback.
 */
export const SpriteSheetPet: React.FC<SpriteSheetPetProps> = ({
  character,
  emotion,
  motion,
  onPatHead,
  onPokeCheek,
}) => {
  const spec = character.manifest.spritesheet;
  const effects = character.manifest.effects ?? { hologram: false, float: false };
  const sheetUrl = toAssetUrl(character.spritesheetPath ?? null);
  const soundUrl = toAssetUrl(character.soundPath ?? null);

  const cols = Math.max(1, spec?.cols ?? 8);
  const rows = Math.max(1, spec?.rows ?? 9);
  const frameWidth = Math.max(16, spec?.frameWidth ?? 192);
  const frameHeight = Math.max(16, spec?.frameHeight ?? 208);
  const fps = Math.max(1, Math.min(30, spec?.fps ?? 8));

  const rowSpec = resolveSpriteSheetRow(character, emotion);
  const row = Math.max(0, Math.min(rows - 1, rowSpec.row));
  const frames = Math.max(1, Math.min(cols, rowSpec.frames));

  const [frame, setFrame] = useState(0);
  const [muted, setMuted] = useState(false);
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const prevEmotionRef = useRef<PetEmotion>(emotion);

  useEffect(() => {
    setFrame(0);
    if (frames <= 1) return undefined;
    const reduced =
      typeof window !== "undefined" &&
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced) return undefined;

    const interval = window.setInterval(() => {
      setFrame((prev) => (prev + 1) % frames);
    }, Math.round(1000 / fps));
    return () => window.clearInterval(interval);
  }, [emotion, frames, fps]);

  const playSound = useCallback(() => {
    const audio = audioRef.current;
    if (!audio || !soundUrl || muted) return;
    try {
      audio.currentTime = 0;
      audio.volume = 0.65;
      void Promise.resolve(audio.play()).catch(() => undefined);
    } catch {
      // Safe no-op in headless / jsdom environments
    }
  }, [muted, soundUrl]);

  // Play optional completion sound when transitioning from active work/focus into celebration.
  useEffect(() => {
    const prev = prevEmotionRef.current;
    prevEmotionRef.current = emotion;
    if (emotion === "happy" && (prev === "working" || prev === "focus")) {
      playSound();
    }
  }, [emotion, playSound]);

  const posX = cols > 1 ? (frame / (cols - 1)) * 100 : 0;
  const posY = rows > 1 ? (row / (rows - 1)) * 100 : 0;

  const classes = [
    "ambra-sprite-pet",
    "ambra-spritesheet-pet",
    `is-motion-${motion}`,
    effects.float ? "is-float" : "",
    effects.hologram ? "is-hologram" : "",
  ]
    .filter(Boolean)
    .join(" ");

  const handleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const relY = rect.height > 0 ? (e.clientY - rect.top) / rect.height : 1;
    if (relY < 0.34) {
      onPatHead?.();
    } else {
      onPokeCheek?.();
    }
  };

  return (
    <div
      className={classes}
      data-testid="spritesheet-pet"
      data-emotion={emotion}
      data-row={row}
      data-frame={frame}
      data-hologram={effects.hologram ? "true" : "false"}
      role="button"
      tabIndex={0}
      aria-label={`${character.manifest.name} · 精灵图互动`}
      onClick={handleClick}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onPatHead?.();
        }
      }}
    >
      <div className="ambra-sprite-pet-figure ambra-spritesheet-figure">
        <div
          className="ambra-spritesheet-canvas"
          role="img"
          aria-label={`${character.manifest.name}（${emotion}）`}
          style={{
            aspectRatio: `${frameWidth} / ${frameHeight}`,
            backgroundImage: sheetUrl ? `url("${sheetUrl}")` : undefined,
            backgroundSize: `${cols * 100}% ${rows * 100}%`,
            backgroundPosition: `${posX.toFixed(4)}% ${posY.toFixed(4)}%`,
            imageRendering: spec?.pixelated ? "pixelated" : "auto",
          }}
        />
      </div>

      {soundUrl && (
        <>
          <audio ref={audioRef} src={soundUrl} preload="metadata" />
          <button
            type="button"
            className="ambra-spritesheet-sound-btn"
            data-testid="spritesheet-sound-btn"
            aria-label={muted ? "开启桌宠提示音" : "静音桌宠提示音"}
            title={muted ? "已静音，点击开启并试听" : "点击静音（右键试听）"}
            onClick={(e) => {
              e.stopPropagation();
              const nextMuted = !muted;
              setMuted(nextMuted);
              if (!nextMuted && audioRef.current) {
                try {
                  audioRef.current.currentTime = 0;
                  audioRef.current.volume = 0.65;
                  void Promise.resolve(audioRef.current.play()).catch(() => undefined);
                } catch {
                  // Ignore in test environments
                }
              }
            }}
          >
            {muted ? <VolumeX size={11} /> : <Volume2 size={11} />}
          </button>
        </>
      )}
    </div>
  );
};
