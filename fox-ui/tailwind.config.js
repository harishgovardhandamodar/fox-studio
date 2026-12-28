/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        fox: {
          ink: "#171310",
          surface: "#211a16",
          alt: "#2b211b",
          high: "#3a2d24",
          accent: "#ff7a29",
          deep: "#e85d0c",
          amber: "#ffb43a",
          cream: "#fff1e0",
          text: "#f7ead9",
          muted: "#b8a48d",
          faint: "#8a7761",
          border: "#4a3a2c",
          success: "#8fbf6f",
          danger: "#ff5347",
          // Ember Den tokens (spec v2.0)
          ember: "#ff7a29",
          emberglow: "#ff9a5c",
          emberdeep: "#c45a10",
          ink950: "#0a0908",
          ink900: "#141210",
          ink800: "#1f1c19",
          ink700: "#2d2926",
          trust: "#4ade80",
          warn: "#fbbf24",
          info: "#60a5fa",
          violet: "#a78bfa",
        },
      },
    },
  },
  plugins: [],
};
