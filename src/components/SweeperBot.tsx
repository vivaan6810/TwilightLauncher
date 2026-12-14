import type { WeatherKind } from "./Weather";

// Each bot shares the 32 × 20 sweep bounds. The outer tool group scatters
// independently of the hinged arm and its counter-rotating cleaning head.
const bots = {
  petals: <>
    <g className="wheel back">
      <circle cx="11" cy="15" r="5" fill="#322738" />
      <circle cx="11" cy="15" r="3.5" fill="#f19bad" />
      <circle cx="11" cy="15" r="1.7" fill="#fff0de" />
    </g>
    <g className="chassis">
      <path fill="#b65c80" d="M3 9H20L17 14H6Z" />
      <path fill="#ffd6db" d="M2 8H21L19 11H5Z" />
      <circle cx="3" cy="9" r="2.5" fill="#fff1e3" />
    </g>
    <g className="cab">
      <path fill="#ffe6df" d="M8 6L3 2Q2 -1 6 0L12 5L12 0Q14 -3 16 0L16 4Q22 4 21 9Q21 12 13 12Q5 12 8 6" />
      <path stroke="#ed8ca7" strokeWidth="1.5" d="M5 1L10 5M14 0V4" />
      <rect x="11" y="5" width="10" height="6" rx="3" fill="#43263d" />
      <path stroke="#ffdbaf" strokeWidth="1.6" d="M15 7V9M19 7V9" />
    </g>
    <g className="tool">
      <g className="arm" style={{ transformOrigin: "16px 12px", transform: "rotate(calc(var(--raised, 0) * -48deg))" }}>
        <path d="M16 12L25 14" stroke="#f4a5bb" strokeWidth="1.8" strokeLinecap="round" />
        <circle cx="16" cy="12" r=".85" fill="#354153" />
        <g className="head" style={{ transformOrigin: "25px 14px", transform: "rotate(calc(var(--raised, 0) * 35deg))" }}>
          <path fill="#ffe2b9" d="M24 13H28L32 19L29 20L27 17L28 20H22Z" />
          <path fill="#dc6786" d="M24 11H28L30 15H22Z" />
        </g>
      </g>
    </g>
  </>,
  rain: <>
    <g className="wheel back">
      <rect y="13" width="22" height="5" rx="2.5" fill="#17394c" />
      <path stroke="#8feded" strokeWidth="1.5" d="M3 16H9M12 16H19" />
    </g>
    <g className="chassis">
      <path fill="#359898" d="M0 10Q11 5 23 10L20 15H5Z" />
      <path fill="#a7f1d1" d="M0 10H23L21 12H2Z" />
    </g>
    <g className="cab">
      <path fill="#60c9ab" d="M3 10Q1 1 7 1Q10 1 11 5H14Q16 0 20 2Q23 3 22 10Z" />
      <path stroke="#15384b" strokeWidth="5" strokeLinecap="round" d="M7 5h.1M19 5h.1" />
      <path stroke="#eeffbc" strokeWidth="2" d="M7 4V6M19 4V6" />
      <path stroke="#144155" fill="none" d="M11 8Q13 10 15 8" />
    </g>
    <g className="tool">
      <g className="arm" style={{ transformOrigin: "19px 13px", transform: "rotate(calc(var(--raised, 0) * -58deg))" }}>
        <path d="M19 13L26 17" stroke="#79e7cf" strokeWidth="1.8" strokeLinecap="round" />
        <circle cx="19" cy="13" r=".85" fill="#354153" />
        <g className="head" style={{ transformOrigin: "26px 17px", transform: "rotate(calc(var(--raised, 0) * 58deg))" }}>
          <path fill="#d9fcff" d="M21 16H32V18H21Z" />
          <path fill="#489fcb" d="M22 18H32V20H22Z" />
        </g>
      </g>
    </g>
  </>,
  leaves: <>
    <g className="chassis">
      <path fill="#c96732" d="M6 14C-5 9 0 -3 8 0C14 2 10 9 6 6Q4 4 7 3Q0 4 10 11L21 10V15Z" />
      <path fill="#ffbf67" d="M0 5C0 -2 11 -3 11 4Q7 0 4 4L3 3L3 6Z" />
      <path fill="#e49342" d="M5 10H23V14H5Z" />
    </g>
    <g className="wheel back">
      <circle cx="8" cy="15" r="5" fill="#352630" />
      <circle cx="8" cy="15" r="3.3" fill="#d07638" />
      <circle cx="8" cy="15" r="1.5" fill="#ffdc95" />
    </g>
    <g className="wheel front">
      <circle cx="19" cy="17" r="3" fill="#352630" />
      <circle cx="19" cy="17" r="1.5" fill="#ffc367" />
    </g>
    <g className="cab">
      <path fill="#ed914b" d="M12 11V1L16 4H19L22 1V8L24 9L21 12Z" />
      <path fill="#482939" d="M13 5H22V9L17 11L13 9Z" />
      <path stroke="#fff3bf" strokeWidth="1.5" d="M16 6V8M20 6V8" />
      <path fill="#ffe1a2" d="M13 9L18 10L23 9L21 12H15Z" />
    </g>
    <g className="tool">
      <g className="arm" style={{ transformOrigin: "20px 12px", transform: "rotate(calc(var(--raised, 0) * -60deg))" }}>
        <path d="M20 12L26 13" stroke="#ffbc75" strokeWidth="1.8" strokeLinecap="round" />
        <circle cx="20" cy="12" r=".85" fill="#354153" />
        <g className="head" style={{ transformOrigin: "26px 13px", transform: "rotate(calc(var(--raised, 0) * 42deg))" }}>
          <path fill="none" stroke="#ffcf7e" strokeWidth="1.5" d="M23 12L31 14M25 12L23 19M28 13L27 19M31 14V20" />
        </g>
      </g>
    </g>
  </>,
  snow: <>
    <g className="wheel back">
      <rect x="1" y="12" width="21" height="8" rx="4" fill="#213043" />
      <path stroke="#88abc5" strokeWidth="4" strokeLinecap="round" d="M5 16H18" />
      <path stroke="#324d68" strokeWidth="2" d="M6 15V17M11 15V17M16 15V17" />
    </g>
    <g className="chassis">
      <path fill="#5485b5" d="M1 6H6V10H21L25 14H0Z" />
      <path stroke="#cceeff" strokeWidth="2" d="M1 12H22" />
      <path fill="#ffae51" d="M1 4H5V7H1Z" />
    </g>
    <g className="cab">
      <path stroke="#edfaff" strokeWidth="5" strokeLinecap="round" d="M9 3h.1M19 3h.1" />
      <rect x="6" y="2" width="16" height="10" rx="3" fill="#edfaff" />
      <rect x="9" y="4" width="12" height="6" rx="2" fill="#233f60" />
      <path stroke="#92f7ff" strokeWidth="2" d="M12 6V8M18 6V8" />
      <path fill="#ff894e" d="M5 10H22V12H5Z" />
    </g>
    <g className="tool">
      <g className="arm" style={{ transformOrigin: "19px 13px", transform: "rotate(calc(var(--raised, 0) * -65deg))" }}>
        <path d="M19 13L24 14" stroke="#9dceff" strokeWidth="1.8" strokeLinecap="round" />
        <circle cx="19" cy="13" r=".85" fill="#354153" />
        <g className="head" style={{ transformOrigin: "24px 14px", transform: "rotate(calc(var(--raised, 0) * 54deg))" }}>
          <path fill="#8ab4d5" d="M22 9L26 8Q26 15 32 18V20H25Q21 16 22 9" />
          <path fill="#ecfaff" d="M24 9L26 8Q26 15 32 18V20Q24 17 24 9" />
        </g>
      </g>
    </g>
  </>,
} satisfies Record<WeatherKind, JSX.Element>;

export function SweeperBot({ kind }: { kind: WeatherKind }) {
  return <svg width="40" height="25" viewBox="0 0 32 20" focusable="false" aria-hidden="true">
    {bots[kind]}
  </svg>;
}
