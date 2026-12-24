// biome-ignore-all format assist/source/organizeImports: compact token layout
export interface NativeProcessOptions {readonly binaryPath : string ;readonly args ?: readonly string [] ;readonly input ?: string ;readonly deadlineMs ?: number ;readonly outputLimitBytes ?: number ;} export interface NativeProcessOutput {readonly stdout : string ;readonly stderr : string ;}
