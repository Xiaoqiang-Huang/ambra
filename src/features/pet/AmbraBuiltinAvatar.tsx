import React, { useEffect, useRef, useState } from "react";
import tieshanKunSheet from "../../assets/pet/tieshan-kun-sheet.webp";
import { BUILTIN_PET_NAME, type PetEmotion, type PetMotion } from "../../stores/petStore";

export interface AmbraBuiltinAvatarProps {
  emotion: PetEmotion;
  motion: PetMotion;
  onPatHead?: () => void;
  onPokeCheek?: () => void;
}

interface FloatingParticle {
  id: number;
  symbol: string;
  x: number;
  y: number;
}

export interface BuiltinSheetRowConfig {
  row: number;
  frames: number;
  fps: number;
  anim: string;
  label: string;
}

const SHEET_COLS = 8;
const SHEET_ROWS = 9;
const FRAME_WIDTH = 192;
const FRAME_HEIGHT = 208;

/**
 * Row and populated-frame mapping for the MIT-licensed TieShan Kun 8x9 (192x208) sprite sheet
 * from `chen0416ccc-cpu/cxk-codex-pet`. Each row uses only its populated cells so trailing
 * transparent cells never flash.
 */
export const BUILTIN_SHEET_STATES: Record<PetEmotion, BuiltinSheetRowConfig> = {
  idle: { row: 0, frames: 6, fps: 6, anim: "is-dribble", label: "铁山靠待机" },
  happy: { row: 4, frames: 5, fps: 9, anim: "is-spin", label: "欢呼跳跃" },
  thinking: { row: 8, frames: 6, fps: 6, anim: "is-spin-slow", label: "歪头思索" },
  working: { row: 1, frames: 8, fps: 10, anim: "is-crossover", label: "全速运球" },
  focus: { row: 7, frames: 6, fps: 8, anim: "is-aim", label: "专注铁山靠" },
  shy: { row: 3, frames: 4, fps: 7, anim: "is-hug", label: "挥手互动" },
  sleepy: { row: 6, frames: 6, fps: 5, anim: "is-rest", label: "背身小憩" },
};

/**
 * Built-in desktop pet "练习生阿坤": renders the MIT-licensed TieShan Kun 8x9 frame-animated
 * sprite sheet (shoulder-bump stance, grey plaid trousers, suspenders, basketball dribbling)
 * with subtle mouse parallax, floating reaction particles, and zero pedestal.
 */
export const AmbraBuiltinAvatar: React.FC<AmbraBuiltinAvatarProps> = ({
  emotion,
  motion,
  onPatHead,
  onPokeCheek,
}) => {
  const stageRef = useRef<HTMLDivElement | null>(null);
  const [frame, setFrame] = useState(0);
  const [tilt, setTilt] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [particles, setParticles] = useState<FloatingParticle[]>([]);
  const seqRef = useRef(0);

  const rowSpec = BUILTIN_SHEET_STATES[emotion] ?? BUILTIN_SHEET_STATES.idle;

  useEffect(() => {
    setFrame(0);
    if (rowSpec.frames <= 1) return undefined;
    const reduced =
      typeof window !== "undefined" &&
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced) return undefined;

    const timer = window.setInterval(() => {
      setFrame((prev) => (prev + 1) % rowSpec.frames);
    }, Math.round(1000 / rowSpec.fps));
    return () => window.clearInterval(timer);
  }, [emotion, rowSpec.frames, rowSpec.fps]);

  useEffect(() => {
    const handlePointerMove = (e: MouseEvent) => {
      const el = stageRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) return;
      const cx = rect.left + rect.width / 2;
      const cy = rect.top + rect.height * 0.42;
      const nx = Math.max(-1, Math.min(1, (e.clientX - cx) / 260));
      const ny = Math.max(-1, Math.min(1, (e.clientY - cy) / 240));
      setTilt({ x: nx, y: ny });
    };
    window.addEventListener("mousemove", handlePointerMove, { passive: true });
    return () => window.removeEventListener("mousemove", handlePointerMove);
  }, []);

  const spawnParticle = (symbol: string, x: number, y: number) => {
    seqRef.current += 1;
    const id = seqRef.current;
    setParticles((prev) => [...prev.slice(-4), { id, symbol, x, y }]);
    window.setTimeout(() => {
      setParticles((prev) => prev.filter((p) => p.id !== id));
    }, 850);
  };

  const posX = (frame / (SHEET_COLS - 1)) * 100;
  const posY = (rowSpec.row / (SHEET_ROWS - 1)) * 100;
  const parallaxStyle: React.CSSProperties = {
    transform: `perspective(720px) rotateY(${(tilt.x * 4.5).toFixed(2)}deg) rotateX(${(-tilt.y * 2.5).toFixed(2)}deg) translate3d(${(tilt.x * 2).toFixed(1)}px, ${(tilt.y * 1.2).toFixed(1)}px, 0)`,
  };

  return (
    <div
      ref={stageRef}
      className={`ambra-pet-avatar-stage ambra-mascot-stage ambra-real-pet-stage is-motion-${motion}`}
      data-testid="ambra-builtin-avatar"
      data-emotion={emotion}
      data-row={rowSpec.row}
      data-frame={frame}
    >
      {particles.map((p) => (
        <span
          key={p.id}
          className="ambra-pet-particle"
          style={{ left: `${p.x}%`, top: `${p.y}%` }}
          aria-hidden="true"
        >
          {p.symbol}
        </span>
      ))}

      {emotion === "thinking" && (
        <div className="ambra-real-pet-indicator ambra-real-pet-dots" aria-hidden="true">
          <span />
          <span />
          <span />
        </div>
      )}

      {emotion === "sleepy" && (
        <span className="ambra-real-pet-indicator ambra-real-pet-zzz" aria-hidden="true">
          Zzz
        </span>
      )}

      <div className="ambra-real-pet-floor-shadow" aria-hidden="true" />

      <div className="ambra-real-pet-parallax" style={parallaxStyle}>
        <div
          className="ambra-real-pet-figure ambra-builtin-sheet-figure"
          data-testid="mascot-basketball"
          data-anim={rowSpec.anim}
        >
          <div
            className="ambra-builtin-sheet-canvas"
            role="img"
            aria-label={`${BUILTIN_PET_NAME} · ${rowSpec.label}`}
            style={{
              aspectRatio: `${FRAME_WIDTH} / ${FRAME_HEIGHT}`,
              backgroundImage: `url("${tieshanKunSheet}")`,
              backgroundSize: `${SHEET_COLS * 100}% ${SHEET_ROWS * 100}%`,
              backgroundPosition: `${posX.toFixed(4)}% ${posY.toFixed(4)}%`,
            }}
          />
        </div>
      </div>

      {/* Interactive hit zones: upper third pats head, lower two thirds pokes / interacts */}
      <button
        type="button"
        className="ambra-real-pet-hit ambra-real-pet-hit-head"
        aria-label={`摸摸${BUILTIN_PET_NAME}的头`}
        data-testid="pet-hit-head"
        onClick={() => {
          spawnParticle("🏀", 30 + Math.random() * 40, 10);
          onPatHead?.();
        }}
      />
      <button
        type="button"
        className="ambra-real-pet-hit ambra-real-pet-hit-body"
        aria-label={`和${BUILTIN_PET_NAME}互动`}
        data-testid="pet-hit-body"
        onClick={() => {
          spawnParticle("♪", 32 + Math.random() * 38, 34);
          onPokeCheek?.();
        }}
      />
    </div>
  );
};
