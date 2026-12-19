import { build } from 'esbuild';
import { mkdir, readFile, writeFile, copyFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const out = resolve(process.argv[2], 'connect');
await mkdir(out, { recursive: true });
const env = process.env;
// Public Firebase web identifiers only. Keep the desktop editor and credentials out of this bundle.
const config = {
  apiKey: env.VITE_FIREBASE_API_KEY,
  projectId: env.VITE_FIREBASE_PROJECT_ID,
  appId: env.VITE_FIREBASE_APP_ID,
  storageBucket: env.VITE_FIREBASE_STORAGE_BUCKET,
  messagingSenderId: env.VITE_FIREBASE_MESSAGING_SENDER_ID,
  authDomain: env.VITE_FIREBASE_AUTH_DOMAIN,
  siteKey: env.VITE_RECAPTCHA_SITE_KEY,
};
if (config.projectId && config.projectId !== 'vibe-daw') throw new Error('Unexpected Vibe Firebase project.');
await writeFile(resolve(out, 'config.json'), JSON.stringify(config));
await copyFile(resolve(root, 'sync/connect.html'), resolve(out, 'index.html'));
await copyFile(resolve(root, 'sync/connect.css'), resolve(out, 'connect.css'));
for (const name of ['terms', 'privacy']) {
  const page = await readFile(resolve(root, 'legal/versions/2026-10-20', name + '.html'), 'utf8');
  await writeFile(resolve(out, name + '.html'), page.replaceAll('href="/terms/"','href="terms.html"').replaceAll('href="/privacy/"','href="privacy.html"'));
}
await build({ absWorkingDir: root, entryPoints: ['sync/connect.mjs'], outfile: resolve(out, 'connect.js'),
  bundle: true, platform: 'browser', format: 'esm', target: 'es2022', minify: true, legalComments: 'inline' });
