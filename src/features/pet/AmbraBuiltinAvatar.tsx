import React, { useEffect, useRef, useState } from "react";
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

/** Where the basketball sits (and how it moves) for each emotion. */
const BALL_POSE: Record<PetEmotion, { x: number; y: number; anim: string }> = {
  idle: { x: 120, y: 150, anim: "is-dribble" },
  happy: { x: 121, y: 70, anim: "is-spin" },
  thinking: { x: 121, y: 70, anim: "is-spin-slow" },
  working: { x: 80, y: 152, anim: "is-crossover" },
  focus: { x: 80, y: 96, anim: "is-aim" },
  shy: { x: 80, y: 116, anim: "is-hug" },
  sleepy: { x: 46, y: 154, anim: "is-rest" },
};

const BODY_ANIM: Record<PetEmotion, string> = {
  idle: "is-bob",
  happy: "is-groove",
  thinking: "is-bob",
  working: "is-bob-fast",
  focus: "is-still",
  shy: "is-still",
  sleepy: "is-lean",
};

/**
 * Original built-in desktop pet "练习生阿坤": a cute chibi basketball-trainee cartoon mascot
 * (fluffy silver-grey center-parted hair, dark top with white Y-strap suspender pants, court
 * sneakers) with an animated basketball for each emotion. Pure SVG + CSS keyframes, no assets.
 */
export const AmbraBuiltinAvatar: React.FC<AmbraBuiltinAvatarProps> = ({
  emotion,
  motion,
  onPatHead,
  onPokeCheek,
}) => {
  const svgRef = useRef<SVGSVGElement | null>(null);
  const [look, setLook] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [blinking, setBlinking] = useState(false);
  const [particles, setParticles] = useState<FloatingParticle[]>([]);
  const seqRef = useRef(0);

  useEffect(() => {
    const handlePointerMove = (e: MouseEvent) => {
      const el = svgRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) return;
      const cx = rect.left + rect.width / 2;
      const cy = rect.top + rect.height * 0.36;
      setLook({
        x: Math.max(-1, Math.min(1, (e.clientX - cx) / 180)),
        y: Math.max(-1, Math.min(1, (e.clientY - cy) / 160)),
      });
    };
    window.addEventListener("mousemove", handlePointerMove, { passive: true });
    return () => window.removeEventListener("mousemove", handlePointerMove);
  }, []);

  useEffect(() => {
    const interval = window.setInterval(() => {
      setBlinking(true);
      window.setTimeout(() => setBlinking(false), 140);
    }, 3900);
    return () => window.clearInterval(interval);
  }, []);

  const spawnParticle = (symbol: string, x: number, y: number) => {
    seqRef.current += 1;
    const id = seqRef.current;
    setParticles((prev) => [...prev.slice(-4), { id, symbol, x, y }]);
    window.setTimeout(() => {
      setParticles((prev) => prev.filter((p) => p.id !== id));
    }, 850);
  };

  const pupilDx = look.x * 2.6;
  const pupilDy = look.y * 2;
  const headTx = look.x * 1.8;
  const headTy = look.y * 1.2;
  const eyesClosed = emotion === "happy" || emotion === "sleepy" || blinking;
  const showBlush = emotion === "shy" || emotion === "happy";
  const ball = BALL_POSE[emotion];

  return (
    <div
      className={`ambra-pet-avatar-stage ambra-mascot-stage is-motion-${motion}`}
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

      <svg
        ref={svgRef}
        viewBox="0 0 160 176"
        className="ambra-pet-svg"
        role="img"
        aria-label={`${BUILTIN_PET_NAME} · 内置桌宠立绘`}
      >
        <defs>
          <linearGradient id="mascotHair" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#F2F4F8" />
            <stop offset="55%" stopColor="#C6CBD5" />
            <stop offset="100%" stopColor="#9CA3B0" />
          </linearGradient>
          <radialGradient id="mascotBall" cx="0.35" cy="0.3" r="0.8">
            <stop offset="0%" stopColor="#FFB45E" />
            <stop offset="70%" stopColor="#F07F1F" />
            <stop offset="100%" stopColor="#C85E0E" />
          </radialGradient>
        </defs>

        <ellipse cx="80" cy="170" rx="30" ry="3.6" className="ambra-mascot-shadow" />

        <g className={`ambra-mascot-body ${BODY_ANIM[emotion]}`}>
          {/* Sneakers */}
          <path d="M60 160 h17 v6 h-21 a4 4 0 0 1 4 -6z" fill="#FFFFFF" stroke="#2B2B31" strokeWidth="1.4" />
          <path d="M83 160 h17 a4 4 0 0 1 4 6 h-21z" fill="#FFFFFF" stroke="#2B2B31" strokeWidth="1.4" />
          <path d="M57 164 h20 M83 164 h20" stroke="#E2502C" strokeWidth="1.4" />
          {/* White suspender pants */}
          <path d="M58 124 h44 l-2 37 h-17 l-3 -24 l-3 24 h-17z" fill="#F7F7F9" stroke="#2B2B31" strokeWidth="1.4" />
          {/* Dark top */}
          <path d="M56 100 q24 -9 48 0 l2 28 h-52z" fill="#26262C" />
          {/* Sleeves + arms */}
          <path d="M57 102 q-10 6 -12 20" stroke="#26262C" strokeWidth="9" strokeLinecap="round" fill="none" />
          <path d="M103 102 q10 6 13 18" stroke="#26262C" strokeWidth="9" strokeLinecap="round" fill="none" />
          <circle cx="45" cy="124" r="4.6" fill="#FFE3CF" />
          <circle cx="117" cy="121" r="4.6" fill="#FFE3CF" />
          {/* Y-strap suspenders */}
          <path d="M66 101 l8 25 M94 101 l-8 25" stroke="#FFFFFF" strokeWidth="4" strokeLinecap="round" />
          <circle cx="74" cy="126" r="1.8" fill="#2B2B31" />
          <circle cx="86" cy="126" r="1.8" fill="#2B2B31" />

          {/* Head */}
          <g transform={`translate(${headTx} ${headTy})`}>
            <rect x="74" y="88" width="12" height="10" rx="4" fill="#FFE3CF" />
            <ellipse cx="80" cy="62" rx="33" ry="31" fill="#FFE3CF" />
            {/* Fluffy silver-grey center-parted hair */}
            <path
              d="M46 64 q-4 -36 34 -36 q38 0 34 36 q-6 -14 -14 -18 q-8 10 -20 8 q-4 -3 -0 -14 q-2 10 -12 14 q-10 0 -14 -6 q-6 6 -8 16z"
              fill="url(#mascotHair)"
              stroke="#8E95A2"
              strokeWidth="1"
            />
            <path d="M80 29 q-2 10 -1 18" stroke="#8E95A2" strokeWidth="1.1" fill="none" />
            <path d="M58 40 q8 -6 16 -6" stroke="#FFFFFF" strokeWidth="2" strokeLinecap="round" opacity="0.8" fill="none" />

            {/* Eyes */}
            {eyesClosed ? (
              <g stroke="#2B2B31" strokeWidth="2" strokeLinecap="round" fill="none" data-testid="mascot-eyes-closed">
                {emotion === "sleepy" ? (
                  <>
                    <path d="M62 68 h9" />
                    <path d="M89 68 h9" />
                  </>
                ) : (
                  <>
                    <path d="M61 69 q5 -6 10 0" />
                    <path d="M89 69 q5 -6 10 0" />
                  </>
                )}
              </g>
            ) : (
              <g data-testid="mascot-eyes-open">
                <ellipse cx="66" cy="67" rx="5.4" ry="6.4" fill="#FFFFFF" />
                <ellipse cx="94" cy="67" rx="5.4" ry="6.4" fill="#FFFFFF" />
                <circle cx={66 + pupilDx} cy={68 + pupilDy} r="3.4" fill="#2B2B31" />
                <circle cx={94 + pupilDx} cy={68 + pupilDy} r="3.4" fill="#2B2B31" />
                <circle cx={67.2 + pupilDx} cy={66.6 + pupilDy} r="1.1" fill="#FFFFFF" />
                <circle cx={95.2 + pupilDx} cy={66.6 + pupilDy} r="1.1" fill="#FFFFFF" />
              </g>
            )}
            {emotion === "focus" && (
              <path d="M60 58 l11 2 M100 58 l-11 2" stroke="#5B5F68" strokeWidth="1.8" strokeLinecap="round" />
            )}
            {showBlush && (
              <g fill="#FF8FA3" opacity="0.55">
                <ellipse cx="59" cy="77" rx="5" ry="2.6" />
                <ellipse cx="101" cy="77" rx="5" ry="2.6" />
              </g>
            )}
            {/* Mouth */}
            {emotion === "happy" ? (
              <path d="M73 79 q7 8 14 0z" fill="#C2413A" />
            ) : emotion === "sleepy" ? (
              <ellipse cx="80" cy="81" rx="2.4" ry="1.8" fill="#C2413A" />
            ) : emotion === "thinking" ? (
              <path d="M75 81 q5 -2 10 1" stroke="#2B2B31" strokeWidth="1.6" fill="none" strokeLinecap="round" />
            ) : (
              <path d="M74 79 q6 5 12 0" stroke="#2B2B31" strokeWidth="1.8" fill="none" strokeLinecap="round" />
            )}
          </g>
        </g>

        {/* Animated basketball */}
        <g transform={`translate(${ball.x} ${ball.y})`}>
          {(ball.anim === "is-dribble" || ball.anim === "is-crossover") && (
            <ellipse cx="0" cy="13" rx="9" ry="2" className="ambra-mascot-ball-shadow" />
          )}
          <g className={`ambra-mascot-ball ${ball.anim}`} data-testid="mascot-basketball" data-anim={ball.anim}>
            <circle r="10.5" fill="url(#mascotBall)" stroke="#7A3307" strokeWidth="1.2" />
            <path d="M-10.5 0 h21 M0 -10.5 v21" stroke="#7A3307" strokeWidth="1" />
            <path d="M-7.4 -7.4 q5 7.4 0 14.8 M7.4 -7.4 q-5 7.4 0 14.8" stroke="#7A3307" strokeWidth="1" fill="none" />
          </g>
        </g>

        {emotion === "thinking" && (
          <g className="ambra-mascot-dots" fill="#9CA3B0">
            <circle cx="112" cy="30" r="2.2" />
            <circle cx="120" cy="22" r="2.8" />
            <circle cx="130" cy="13" r="3.4" />
          </g>
        )}
        {emotion === "sleepy" && (
          <text x="108" y="32" className="ambra-mascot-zzz" fontSize="13" fontWeight="700" fill="#8E95A2">
            Zzz
          </text>
        )}

        {/* Interaction hit areas */}
        <rect
          x="44"
          y="24"
          width="72"
          height="40"
          fill="transparent"
          style={{ cursor: "grab" }}
          data-testid="pet-hit-head"
          onClick={() => {
            spawnParticle("🏀", 30 + Math.random() * 40, 12);
            onPatHead?.();
          }}
        />
        <rect
          x="44"
          y="64"
          width="72"
          height="100"
          fill="transparent"
          style={{ cursor: "pointer" }}
          data-testid="pet-hit-body"
          onClick={() => {
            spawnParticle("♪", 32 + Math.random() * 38, 34);
            onPokeCheek?.();
          }}
        />
      </svg>
    </div>
  );
};
