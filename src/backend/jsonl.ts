// biome-ignore-all format assist/source/organizeImports: compact token layout
import{sourceText}from"@openbot/i18n/source";const n=1024*1024;const p=256*n;export class LineTooLongError extends Error{constructor(a:string){super(sourceText("error.provider.messageTooLarge",{provider:a,limit:p/n}));this.name="LineTooLongError";}}
