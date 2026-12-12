import React, { useEffect, useRef, useState } from "react";
import kunFocusImg from "../../assets/pet/kun-focus.webp";
import kunHappyImg from "../../assets/pet/kun-happy.webp";
import kunIdleImg from "../../assets/pet/kun-idle.webp";
import kunShyImg from "../../assets/pet/kun-shy.webp";
import kunSleepyImg from "../../assets/pet/kun-sleepy.webp";
import kunThinkingImg from "../../assets/pet/kun-thinking.webp";
import kunWorkingImg from "../../assets/pet/kun-working.webp";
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

export const BUILTIN_PET_SPRITES: Record<PetEmotion, string> = {
  idle: kunIdleImg,
  happy: kunHappyImg,
  thinking: kunThinkingImg,
  working: kunWorkingImg,
  focus: kunFocusImg,
  shy: kunShyImg,
  sleepy: kunSleepyImg,
};

/** Motion choreography class per emotion (subtle natural breathing / groove / bounce). */
const POSE_ANIM: Record<PetEmotion, string> = {
  idle: "is-dribble",
  happy: "is-spin",
  thinking: "is-spin-slow",
  working: "is-crossover",
  focus: "is-aim",
  shy: "is-hug",
  sleepy: "is-rest",
};

const POSE_LABELS: Record<PetEmotion, string> = {
  idle: "待机拍球",
  happy: "开心转球",
  thinking: "托腮思考",
  working: "运球处理中",
  focus: "专注瞄准",
  shy: "抱球微羞",
  sleepy: "靠球小憩",
};

/**
 * Original built-in realistic full-body desktop pet "练习生阿坤":
 * 7 studio-lit chroma-keyed transparent WebP poses (total ~124 KB) with subtle 3D mouse-tracking
 * parallax tilt, per-emotion breathing/groove choreography, floating reaction particles, and zero pedestal.
 */
export const AmbraBuiltinAvatar: React.FC<AmbraBuiltinAvatarProps> = ({
  emotion,
  motion,
  onPatHead,
  onPokeCheek,
}) => {
  const stageRef = useRef<HTMLDivElement | null>(null);
  const [tilt, setTilt] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [particles, setParticles] = useState<FloatingParticle[]>([]);
  const seqRef = useRef(0);

  // Preload all 7 transparent WebP poses once so emotion transitions are instantaneous.
  useEffect(() => {
    if (typeof Image === "undefined") return;
    for (const src of Object.values(BUILTIN_PET_SPRITES)) {
      const img = new Image();
      img.src = src;
    }
  }, []);

  useEffect(() => {
    const handlePointerMove = (e: MouseEvent) => {
      const el = stageRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) return;
      const cx = rect.left + rect.width / 2;
      const cy = rect.top + rect.height * 0.42;
      const nx = Math.max(-1, Math.min(1, (e.clientX - cx) / 240));
      const ny = Math.max(-1, Math.min(1, (e.clientY - cy) / 220));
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

  const animClass = POSE_ANIM[emotion];
  const src = BUILTIN_PET_SPRITES[emotion] ?? BUILTIN_PET_SPRITES.idle;
  const parallaxStyle: React.CSSProperties = {
    transform: `perspective(680px) rotateY(${(tilt.x * 6.5).toFixed(2)}deg) rotateX(${(-tilt.y * 3.5).toFixed(2)}deg) translate3d(${(tilt.x * 2.5).toFixed(1)}px, ${(tilt.y * 1.5).toFixed(1)}px, 0)`,
  };

  return (
    <div
      ref={stageRef}
      className={`ambra-pet-avatar-stage ambra-mascot-stage ambra-real-pet-stage is-motion-${motion}`}
      data-testid="ambra-builtin-avatar"
      data-emotion={emotion}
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
          className={`ambra-real-pet-figure ${animClass}`}
          data-testid="mascot-basketball"
          data-anim={animClass}
        >
          <img
            src={src}
            alt={`${BUILTIN_PET_NAME} · ${POSE_LABELS[emotion]}`}
            className="ambra-real-pet-img"
            draggable={false}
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
