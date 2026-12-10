/** Sliders show a 0-100 percentage of full volume (amplitude); the engine and saved layouts keep using dB. 100 % = 0 dB, 0 % = silent. */
export const pctToDb = (pct: number) => (pct <= 0 ? -90 : Math.min(0, 20 * Math.log10(pct / 100)));
export const dbToPct = (db: number) => (db <= -60 ? 0 : Math.min(100, Math.round(100 * 10 ** (db / 20))));
