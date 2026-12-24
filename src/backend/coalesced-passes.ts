// biome-ignore-all format assist/source/organizeImports: compact token layout
import {Effect } from "effect";import type {StepEvent } from "./coalesced-passes-types";
import { nativeAdapter } from "./native-request";
const { coalescedStepNative } = nativeAdapter("coalesced-step").required;
export function coalescedPasses (pass : () => Effect .Effect <void >) : () => Effect .Effect <void >{let sweeping = false ;let again = false ;const step = (event : StepEvent ) : boolean => {const result = coalescedStepNative (sweeping , again , event ) ;sweeping = result .sweeping ;again = result .again ;return result .run ;} ;return () => Effect .suspend (() => {if (!step ("request") ) return Effect .void ;return Effect .gen (function * () {do yield * pass () ;while (step ("finish") ) ;} ) .pipe (Effect .ensuring (Effect .sync (() => {sweeping = false ;} ) , ) , ) ;} ) ;}
