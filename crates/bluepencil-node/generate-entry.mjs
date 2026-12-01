import { readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs';
const declarations = readFileSync(new URL('./index.d.ts', import.meta.url), 'utf8');
const names = [...declarations.matchAll(/export declare function (\w+)/g)].map(m => m[1]);
if (!names.length) throw new Error('No native declarations found');
writeFileSync(new URL('./index.mjs', import.meta.url), "import binding from './index.js';\nexport default binding;\n" + names.map(name => `export const ${name} = binding.${name};\n`).join(''));

const browser = new URL('./browser/package.json', import.meta.url);
if (existsSync(browser)) {
  rmSync(new URL('./browser/.gitignore', import.meta.url), { force: true });
  writeFileSync(browser, JSON.stringify({ private: true, type: 'module' }) + '\n');
}
