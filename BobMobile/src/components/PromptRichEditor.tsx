import React, { forwardRef, useEffect, useImperativeHandle, useMemo, useRef, useState } from 'react'
import { InteractionManager, Keyboard, Platform, StyleSheet, TextInput, View, type StyleProp, type ViewStyle } from 'react-native'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { WebView, type WebViewMessageEvent } from 'react-native-webview'
import { promptCapabilityAppearance, PROMPT_CAPABILITY_TOKEN_SOURCE, type PromptCapabilityOption } from '../promptCapabilities'

export interface PromptRichEditorHandle {
  focus: () => void
  blur: () => void
  insertCapability: (option: PromptCapabilityOption) => void
  replaceRange: (start: number, end: number, replacement: string) => void
  setValue: (value: string, caret?: number) => void
}

interface PromptRichEditorProps {
  value: string
  testID?: string
  capabilities: PromptCapabilityOption[]
  placeholder: string
  editable?: boolean
  style?: StyleProp<ViewStyle>
  onChangeText: (value: string) => void
  onSelectionChange?: (selection: { start: number; end: number }) => void
}

const MIN_HEIGHT = 44
const MAX_HEIGHT = 156

function safeJson(value: unknown) {
  return JSON.stringify(value).replace(/</g, '\\u003c').replace(/>/g, '\\u003e').replace(/&/g, '\\u0026')
}

function editorHtml(initialValue: string, placeholder: string, capabilities: PromptCapabilityOption[], colors: ThemeColors, scheme: string, inputLabel: string) {
  const appearance = promptCapabilityAppearance(scheme)
  return `<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no" />
<style>
  :root { color-scheme: ${scheme}; --prompt-text:${colors.text}; --prompt-muted:${colors.textMuted}; --mention-background:${appearance.background}; }
  html { margin:0; padding:0; background:transparent; }
  body { min-height:100%; margin:0; padding:0; background:transparent; overflow-y:auto; -webkit-overflow-scrolling:touch; font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif; }
  #editor { position:relative; box-sizing:border-box; width:100%; min-height:44px; padding:10px 11px; color:var(--prompt-text); caret-color:var(--prompt-text); font-size:16px; line-height:24px; white-space:pre-wrap; overflow-wrap:anywhere; outline:none; }
  #editor[data-empty="true"]::before { position:absolute; inset:10px 11px auto 11px; content:attr(data-placeholder); color:var(--prompt-muted); pointer-events:none; }
  .capability { display:inline-flex; box-sizing:border-box; max-width:100%; margin:1px 0; padding:0 6px; border:0; border-radius:7px; background:var(--mention-background); font:inherit; line-height:24px; vertical-align:bottom; white-space:nowrap; }
  .capability-label { display:block; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:inherit; font:inherit; font-weight:500; line-height:inherit; }
  .plain-text, .plain-text * { color:var(--prompt-text) !important; caret-color:var(--prompt-text); font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif !important; font-size:16px !important; font-style:normal !important; font-weight:400 !important; line-height:24px !important; }
</style></head><body><div id="editor" role="textbox" aria-label=${safeJson(inputLabel)} aria-multiline="true" contenteditable="true" data-placeholder=${safeJson(placeholder)}></div>
<script>(() => {
  const editor = document.getElementById('editor');
  const appearances = ${safeJson({light:promptCapabilityAppearance('light'),dark:promptCapabilityAppearance('dark')})};
  let mentionColors = appearances[${safeJson(scheme)}].colors;
  let raw = ${safeJson(initialValue)};
  let savedSelection = { start: raw.length, end: raw.length };
  let composing = false;
  let catalog = new Map(${safeJson(capabilities.map(item => [`${item.kind}:${item.id}`, item]))});
  const tokenSource = ${safeJson(PROMPT_CAPABILITY_TOKEN_SOURCE)};
  const pattern = new RegExp(tokenSource,'g');
  const trailingTokenPattern = new RegExp(tokenSource+'[ \\t]*$');
  const esc = value => String(value).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;').replace(/'/g,'&#039;');
  const humanize = id => (id.split('/').filter(Boolean).pop() || id).replace(/^builtin-/,'').replace(/^bob-work-/,'').split(/[._-]+/).filter(Boolean).map(part => part.length <= 3 ? part.toUpperCase() : part.charAt(0).toUpperCase() + part.slice(1)).join(' ');
  function serialize(node) { if (node.nodeType === Node.TEXT_NODE) return node.parentElement?.dataset.plainText ? (node.textContent||'').replace(/\\u200b/g,'') : (node.textContent || ''); if (!(node instanceof HTMLElement)) return Array.from(node.childNodes).map(serialize).join(''); if (node.dataset.plainText) return Array.from(node.childNodes).map(serialize).join('').replace(/\\u200b/g,''); if (node.dataset.rawToken) return node.dataset.rawToken; if (node.tagName === 'BR') return '\\n'; let value = Array.from(node.childNodes).map(serialize).join(''); if ((node.tagName === 'DIV' || node.tagName === 'P') && node.nextSibling && !value.endsWith('\\n')) value += '\\n'; return value; }
  const cleanSerialized = value => value.replace(/\\u00a0/g,' ').replace(/\\u200b/g,'');
  function serializeNodes(nodes, trailingSeparator=true) { const items=Array.from(nodes); const chunks=items.map(serialize); let value=''; for(let index=0;index<items.length;index+=1){value+=chunks[index];const item=items[index];if(item instanceof HTMLElement&&item.dataset.rawToken){const following=cleanSerialized(chunks.slice(index+1).join(''));if((!following&&trailingSeparator)||(following&&!/^\\s/.test(following)))value+=' ';}}return cleanSerialized(value); }
  const serializeRoot = () => serializeNodes(editor.childNodes);
  function rawOffset(container, offset) { const range = document.createRange(); range.selectNodeContents(editor); try { range.setEnd(container, offset); } catch { return raw.length; } return serializeNodes(range.cloneContents().childNodes,false).length; }
  function readSelection() { const selection = window.getSelection(); if (!selection || !selection.rangeCount) return savedSelection; const range = selection.getRangeAt(0); if (!editor.contains(range.startContainer) || !editor.contains(range.endContainer)) return savedSelection; return { start:rawOffset(range.startContainer, range.startOffset), end:rawOffset(range.endContainer, range.endOffset) }; }
  function domPoint(target) { let remaining = Math.max(0,target); function visit(node) { if (node.nodeType === Node.TEXT_NODE) { const value=node.textContent||''; const plain=node.parentElement?.dataset.plainText; const prefix=plain&&value.startsWith('\\u200b')?1:0; const length=plain?value.replace(/\\u200b/g,'').length:value.length; if (remaining <= length) return {node,offset:Math.min(value.length,remaining+prefix)}; remaining-=length; return null; } if (node instanceof HTMLElement && node.dataset.rawToken) { const length=node.dataset.rawToken.length; const parent=node.parentNode||editor; const index=Array.prototype.indexOf.call(parent.childNodes,node); if (remaining < length) return {node:parent,offset:index}; if (remaining === length) { const plain=node.nextElementSibling?.dataset.plainText ? node.nextElementSibling:null; if(plain?.firstChild) { const value=plain.firstChild.textContent||''; return {node:plain.firstChild,offset:value.startsWith('\\u200b')?1:0}; } return {node:parent,offset:index+1}; } remaining-=length; return null; } if (node instanceof HTMLElement && node.tagName === 'BR') { const parent=node.parentNode||editor; const index=Array.prototype.indexOf.call(parent.childNodes,node); if (remaining===0) return {node:parent,offset:index}; remaining-=1; return remaining===0 ? {node:parent,offset:index+1}:null; } for (const child of Array.from(node.childNodes)) { const point=visit(child); if(point) return point; } return null; } return visit(editor)||{node:editor,offset:editor.childNodes.length}; }
  function placeCaret(offset) { const point=domPoint(offset); const range=document.createRange(); range.setStart(point.node,point.offset); range.collapse(true); const selection=window.getSelection(); selection.removeAllRanges(); selection.addRange(range); savedSelection={start:offset,end:offset}; }
  function tokenHtml(kind,id,token) { const option=catalog.get(kind+':'+id)||{}; const label=option.label||humanize(id); return '<span class="capability" contenteditable="false" data-raw-token="'+esc(token)+'" data-kind="'+esc(kind)+'" style="color:'+mentionColors[kind]+'" aria-label="'+esc(kind+' : '+label)+'"><span class="capability-label">@'+esc(label)+'</span></span>'; }
  function plainHtml(value) { const content=esc(value).replace(/\\n/g,'<br>'); return '<span class="plain-text" data-plain-text="true">'+(content||'&#8203;')+'</span>'; }
  function emit() { window.ReactNativeWebView.postMessage(JSON.stringify({ type:'change', text:raw, selection:savedSelection, height:Math.max(44,Math.ceil(editor.scrollHeight)) })); }
  function render(nextRaw, caret) { const wasFocused=document.activeElement===editor; raw=String(nextRaw||'').slice(0,32000); let html=''; let cursor=0; pattern.lastIndex=0; for (const match of raw.matchAll(pattern)) { const index=match.index||0; html+=plainHtml(raw.slice(cursor,index)); html+=tokenHtml(match[1],match[2],match[0]); cursor=index+match[0].length; } html+=plainHtml(raw.slice(cursor)); editor.dataset.empty=raw?'false':'true'; editor.innerHTML=html; const offset=Math.max(0,Math.min(raw.length,caret==null?raw.length:caret)); if(wasFocused)placeCaret(offset);else savedSelection={start:offset,end:offset}; emit(); }
  function focusAt(offset){const caret=Math.max(0,Math.min(raw.length,offset));editor.focus({preventScroll:true});placeCaret(caret);emit();}
  function deletePreviousCapability(event){const selection=readSelection();if(selection.start!==selection.end)return false;const match=raw.slice(0,selection.start).match(trailingTokenPattern);if(!match)return false;event.preventDefault();let start=selection.start-match[0].length;let end=selection.end;if(!/[ \\t]$/.test(match[0])&&/[ \\t]/.test(raw[end]||''))end+=1;if(start>0&&/[ \\t]/.test(raw[start-1]||''))start-=1;render(raw.slice(0,start)+raw.slice(end),start);return true;}
  function syncFromDom(){const selection=readSelection();const nextRaw=serializeRoot();render(nextRaw,Math.min(nextRaw.length,selection.end));}
  editor.addEventListener('beforeinput',event=>{if(event.inputType==='deleteContentBackward')deletePreviousCapability(event);});
  editor.addEventListener('compositionstart',()=>{composing=true;});
  editor.addEventListener('compositionend',()=>{composing=false;syncFromDom();});
  editor.addEventListener('input',()=>{if(!composing)syncFromDom();});
  for (const event of ['keyup','mouseup','touchend']) editor.addEventListener(event,()=>{if(!composing){savedSelection=readSelection();emit();}});
  document.addEventListener('selectionchange',()=>{if(!composing&&document.activeElement===editor){savedSelection=readSelection();emit();}});
  window.BobPrompt = {
    focus(){focusAt(savedSelection.end);},
    setTheme(text,muted,scheme){document.documentElement.style.setProperty('--prompt-text',text);document.documentElement.style.setProperty('--prompt-muted',muted);document.documentElement.style.colorScheme=scheme;const appearance=appearances[scheme]||appearances.dark;mentionColors=appearance.colors;document.documentElement.style.setProperty('--mention-background',appearance.background);for(const node of editor.querySelectorAll('[data-kind]'))node.style.color=mentionColors[node.dataset.kind];},
    setPlaceholder(value){editor.dataset.placeholder=value;},
    setEditable(value){editor.contentEditable=value?'true':'false';},
    setCatalog(items){catalog=new Map(items.map(item=>[item.kind+':'+item.id,item]));render(raw,savedSelection.end);},
    setValue(value,caret){render(value,caret);},
    replaceRange(start,end,replacement){const caret=start+replacement.length;const next=raw.slice(0,start)+replacement+raw.slice(end);render(next,caret);focusAt(caret);},
    insert(option){catalog.set(option.kind+':'+option.id,option);const existing=raw.indexOf(option.token);if(existing>=0){const end=existing+option.token.length;const separator=end>=raw.length||!/\\s/.test(raw[end])?' ':'';if(separator)render(raw.slice(0,end)+separator+raw.slice(end),end+1);focusAt(end+1);return;}const selection=savedSelection;const before=selection.start>0&&!/\\s/.test(raw[selection.start-1])?' ':'';const after=selection.end>=raw.length||!/\\s/.test(raw[selection.end])?' ':'';const insertion=before+option.token+after;const caret=selection.start+insertion.length;render(raw.slice(0,selection.start)+insertion+raw.slice(selection.end),caret);focusAt(caret);}
  };
  render(raw,raw.length);
})();</script></body></html>`
}

export const PromptRichEditor = forwardRef<PromptRichEditorHandle, PromptRichEditorProps>(function PromptRichEditor(
  { value, testID = 'prompt-editor', capabilities, placeholder, editable = true, style, onChangeText, onSelectionChange },
  ref,
) {
  const { colors, scheme } = useTheme()
  const styles = useThemedStyles(themedStyles)
  const webViewRef = useRef<WebView>(null)
  const nativeRef = useRef<TextInput>(null)
  const nativeSelection = useRef({ start: value.length, end: value.length })
  const pendingFocus = useRef(false)
  const rich = Platform.OS !== 'web' && new RegExp(PROMPT_CAPABILITY_TOKEN_SOURCE).test(value)
  const latestValue = useRef(value)
  const ready = useRef(false)
  if (!rich) latestValue.current = value
  const [height, setHeight] = useState(MIN_HEIGHT)
  const source = useMemo(() => ({ html: editorHtml(value, placeholder, capabilities, colors, scheme, testID), baseUrl: 'https://bob.work/' }), [rich])
  const run = (expression: string) => webViewRef.current?.injectJavaScript(`${expression};true;`)
  const focusRich = () => {
    webViewRef.current?.requestFocus()
    run('window.BobPrompt&&window.BobPrompt.focus()')
  }

  function commitNative(next: string, caret: number) {
    latestValue.current = next
    nativeSelection.current = { start: caret, end: caret }
    pendingFocus.current = true
    onChangeText(next); onSelectionChange?.(nativeSelection.current)
    if (!new RegExp(PROMPT_CAPABILITY_TOKEN_SOURCE).test(next)) nativeRef.current?.setNativeProps({ text: next, selection: nativeSelection.current })
  }
  useImperativeHandle(ref, () => ({
    focus: () => { if (rich) focusRich(); else nativeRef.current?.focus() },
    blur: () => {
      pendingFocus.current = false
      nativeRef.current?.blur()
      if (rich) run('document.activeElement&&document.activeElement.blur()')
      Keyboard.dismiss()
    },
    insertCapability: option => {
      if (rich) { webViewRef.current?.requestFocus(); run(`window.BobPrompt&&window.BobPrompt.insert(${safeJson(option)})`); return }
      const raw = latestValue.current, selection = nativeSelection.current
      const existing = raw.indexOf(option.token)
      if (existing >= 0) return
      const before = selection.start > 0 && !/\s/.test(raw[selection.start - 1]!) ? ' ' : ''
      const after = selection.end >= raw.length || !/\s/.test(raw[selection.end]!) ? ' ' : ''
      const insertion = before + option.token + after
      commitNative(raw.slice(0, selection.start) + insertion + raw.slice(selection.end), selection.start + insertion.length)
    },
    replaceRange: (start, end, replacement) => {
      if (rich) { webViewRef.current?.requestFocus(); run(`window.BobPrompt&&window.BobPrompt.replaceRange(${start},${end},${safeJson(replacement)})`) }
      else commitNative(latestValue.current.slice(0, start) + replacement + latestValue.current.slice(end), start + replacement.length)
    },
    setValue: (next, caret = next.length) => {
      latestValue.current = next; nativeSelection.current = { start: caret, end: caret }
      if (rich) run(`window.BobPrompt&&window.BobPrompt.setValue(${safeJson(next)},${caret})`)
      else nativeRef.current?.setNativeProps({ text: next, selection: nativeSelection.current })
    },
  }))
  useEffect(() => {
    ready.current = false
    if (!rich && pendingFocus.current) { pendingFocus.current = false; nativeRef.current?.focus(); nativeRef.current?.setNativeProps({ selection: nativeSelection.current }) }
  }, [rich])

  useEffect(() => {
    if (!rich && pendingFocus.current) { pendingFocus.current = false; nativeRef.current?.focus(); nativeRef.current?.setNativeProps({ selection: nativeSelection.current }) }
  }, [rich, value])

  useEffect(() => {
    if (!ready.current || value === latestValue.current) return
    latestValue.current = value
    run(`window.BobPrompt&&window.BobPrompt.setValue(${safeJson(value)},${value.length})`)
  }, [value])
  useEffect(() => { if (ready.current) run(`window.BobPrompt&&window.BobPrompt.setCatalog(${safeJson(capabilities)})`) }, [capabilities])
  useEffect(() => { if (ready.current) run(`window.BobPrompt&&window.BobPrompt.setEditable(${editable ? 'true' : 'false'})`) }, [editable])

  useEffect(() => { if (ready.current) run(`window.BobPrompt&&window.BobPrompt.setTheme(${safeJson(colors.text)},${safeJson(colors.textMuted)},${safeJson(scheme)})`) }, [colors, scheme])
  useEffect(() => { if (ready.current) run(`window.BobPrompt&&window.BobPrompt.setPlaceholder(${safeJson(placeholder)})`) }, [placeholder])

  if (!rich) return <TextInput maxFontSizeMultiplier={2} ref={nativeRef} testID={testID} autoCorrect={!value.trimStart().startsWith('/')} spellCheck={!value.trimStart().startsWith('/')} maxLength={32000} accessibilityLabel={placeholder} editable={editable} value={value} onChangeText={next => { latestValue.current = next; if (new RegExp(PROMPT_CAPABILITY_TOKEN_SOURCE).test(next)) pendingFocus.current = true; onChangeText(next) }} onSelectionChange={event => { nativeSelection.current = event.nativeEvent.selection; onSelectionChange?.(event.nativeEvent.selection) }} onContentSizeChange={event => setHeight(Math.min(MAX_HEIGHT, Math.max(MIN_HEIGHT, event.nativeEvent.contentSize.height)))} multiline placeholder={placeholder} placeholderTextColor={colors.textMuted} style={[styles.fallback, style, { minHeight: MIN_HEIGHT, maxHeight: MAX_HEIGHT, height }]} />

  return <View style={[styles.shell, style, { height }]}>
    <WebView
      ref={webViewRef}
      source={source}
      style={styles.webView}
      containerStyle={styles.container}
      originWhitelist={['*']}
      onShouldStartLoadWithRequest={request => request.url === 'about:blank' || request.url === 'https://bob.work/'}
      scrollEnabled={height >= MAX_HEIGHT}
      nestedScrollEnabled
      bounces={false}
      showsVerticalScrollIndicator={height >= MAX_HEIGHT}
      keyboardDisplayRequiresUserAction={false}
      hideKeyboardAccessoryView
      onLoadEnd={() => {
        ready.current = true
        run(`window.BobPrompt&&window.BobPrompt.setValue(${safeJson(value)},${value.length})`)
        run(`window.BobPrompt&&window.BobPrompt.setTheme(${safeJson(colors.text)},${safeJson(colors.textMuted)},${safeJson(scheme)})`)
        run(`window.BobPrompt&&window.BobPrompt.setCatalog(${safeJson(capabilities)})`)
        run(`window.BobPrompt&&window.BobPrompt.setEditable(${editable ? 'true' : 'false'})`)
        if (pendingFocus.current) {
          // The native input must finish resigning focus before WebKit takes it.
          InteractionManager.runAfterInteractions(() => {
            if (!ready.current || !pendingFocus.current) return
            pendingFocus.current = false
            focusRich()
          })
        }
      }}
      onMessage={(event: WebViewMessageEvent) => {
        try {
          const message = JSON.parse(event.nativeEvent.data) as { type: string; text?: string; selection?: { start: number; end: number }; height?: number }
          if (message.type !== 'change') return
          if (typeof message.height === 'number') setHeight(Math.min(MAX_HEIGHT, Math.max(MIN_HEIGHT, message.height)))
          if (message.selection) onSelectionChange?.(message.selection)
          if (typeof message.text === 'string') { latestValue.current = message.text; if (!new RegExp(PROMPT_CAPABILITY_TOKEN_SOURCE).test(message.text)) { pendingFocus.current = true; nativeSelection.current = message.selection ?? { start: message.text.length, end: message.text.length } }; onChangeText(message.text) }
        } catch { /* Ignore unrelated WebView messages. */ }
      }}
    />
  </View>
})

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  shell: { flex: 1, minWidth: 0, overflow: 'hidden' },
  container: { flex: 1, minWidth: 0, backgroundColor: 'transparent' },
  webView: { flex: 1, minWidth: 0, backgroundColor: 'transparent' },
  fallback: { flex: 1, minWidth: 0, color: colors.text, fontSize: 16, lineHeight: 24, paddingHorizontal: 11, paddingVertical: 10 },
})
