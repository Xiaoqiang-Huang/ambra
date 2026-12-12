import React from "react";
import { toAssetUrl } from "../../lib/assets";
import type { PetPackDto } from "../../lib/types";
import type { PetEmotion, PetMotion } from "../../stores/petStore";

export interface SpritePetProps {
  character: PetPackDto;
  emotion: PetEmotion;
  motion: PetMotion;
  onPatHead?: () => void;
  onPokeCheek?: () => void;
}

/** Resolves the image for an emotion, falling back to the pack's idle image. */
export function resolveSpriteImage(character: PetPackDto, emotion: PetEmotion): string {
  const path = character.statePaths[emotion] ?? character.statePaths.idle ?? "";
  return toAssetUrl(path);
}

/**
 * Renders a user-installed sprite character (static or animated PNG/GIF/WebP/APNG per emotion)
 * with an optional gentle float and hologram projection effect. Clicking the upper third pats
 * the head, the rest pokes.
 */
export const SpritePet: React.FC<SpritePetProps> = ({
  character,
  emotion,
  motion,
  onPatHead,
  onPokeCheek,
}) => {
  const effects = character.manifest.effects ?? { hologram: false, float: true };
  const src = resolveSpriteImage(character, emotion);
  const size = character.manifest.sprite;
  const classes = [
    "ambra-sprite-pet",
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
      data-testid="sprite-pet"
      data-emotion={emotion}
      data-hologram={effects.hologram ? "true" : "false"}
      role="button"
      tabIndex={0}
      aria-label={`${character.manifest.name} · 点击互动`}
      onClick={handleClick}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onPatHead?.();
        }
      }}
    >
      <div
        className="ambra-sprite-pet-figure"
        style={
          effects.hologram
            ? ({ "--holo-mask": `url("${src}")` } as React.CSSProperties)
            : undefined
        }
      >
        <img
          className="ambra-sprite-pet-img"
          src={src}
          alt={`${character.manifest.name}（${emotion}）`}
          width={size?.width}
          height={size?.height}
          draggable={false}
        />
      </div>
    </div>
  );
};
