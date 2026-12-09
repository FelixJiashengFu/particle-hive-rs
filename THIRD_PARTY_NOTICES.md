# Third-Party Notices

## Liquid Glass UI

The liquid glass shading of the studio interface
(`crates/hive-gpu/src/shaders/glass.wgsl`, `crates/hive-gpu/src/glass.rs`) is a WGSL port of the
lens shader in `src/components/liquid-glass/engine.ts` of **Liquid Glass UI**
(<https://github.com/bilalgursen/liquid-glass>, documentation at
<https://liquidglass.onemorethink.dev/docs>). Its spring constants and the light of a press are
used by `crates/hive-app/src/ui/glass.rs`.

```
MIT License

Copyright (c) 2026 Bilal Abdullah Gürşen

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Yejian PDF

The names, colours and groups of 24 of the studio's themes (`crates/hive-app/src/ui/themes.rs`)
and the way the interface follows a light or dark background come from the reading backgrounds
of **Yejian PDF** (<https://github.com/FelixJiashengFu/Yejian-PDF>), MIT License,
Copyright (c) 2026 Yejian PDF Contributors. The patterns are redrawn as procedural shaders in
`crates/hive-gpu/src/shaders/background.wgsl`; no images are copied.
