/** @type {import('tailwindcss').Config} */
// Fox palette as CSS variables (RGB triples) so the studio-level
// dark/light toggle only flips `:root[data-theme]` in styles.css.
// Semantic colors (accent/ember/success/danger/…) intentionally stay
// constant across themes; surfaces/text/borders flip.
const v = (name) => `rgb(var(--fox-${name}) / <alpha-value>)`;
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        fox: {
          ink: v("ink"),
          surface: v("surface"),
          alt: v("alt"),
          high: v("high"),
          accent: v("accent"),
          deep: v("deep"),
          amber: v("amber"),
          cream: v("cream"),
          text: v("text"),
          muted: v("muted"),
          faint: v("faint"),
          border: v("border"),
          success: v("success"),
          danger: v("danger"),
          // Ember Den tokens (spec v2.0)
          ember: v("ember"),
          emberglow: v("emberglow"),
          emberdeep: v("emberdeep"),
          ink950: v("ink950"),
          ink900: v("ink900"),
          ink800: v("ink800"),
          ink700: v("ink700"),
          trust: v("trust"),
          warn: v("warn"),
          info: v("info"),
          violet: v("violet"),
        },
      },
    },
  },
  plugins: [],
};
