---
version: 1
name: "Kotam"
description: "Görev çubuğu tepsisinde yaşayan, yapay zeka aboneliklerinin kalan limitlerini gösteren koyu, sakin, rakam odaklı Windows paneli; imzası her çubuktaki 'zaman işareti'."
colors:
  canvas: "#0d0d0e"
  surface: "#141516"
  surface-raised: "#1b1c1e"
  hairline: "#26282a"
  text: "#f2f2f3"
  text-mute: "#9c9c9d"
  text-faint: "#6a6b6c"
  primary: "#f2f2f3"
  on-primary: "#0d0d0e"
  ok: "#59d499"
  warn: "#ffc533"
  bad: "#ff6161"
  unknown: "#55575a"
  tick: "#f2f2f3"
  claude: "#d97757"
  codex: "#e8e8e8"
  gemini: "#57a6ff"
  copilot: "#8fa3b8"
  meshy: "#c4e05a"
typography:
  title:
    fontFamily: "Segoe UI Variable Display, Segoe UI"
    fontSize: 15px
    fontWeight: 600
    lineHeight: 20px
  section:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: 13px
    fontWeight: 600
    lineHeight: 18px
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: 12px
    fontWeight: 400
    lineHeight: 16px
  number:
    fontFamily: "Segoe UI Variable Display, Segoe UI"
    fontSize: 20px
    fontWeight: 600
    lineHeight: 24px
    fontFeature: "tnum"
  tray-digits:
    fontFamily: "Segoe UI Variable Display, Segoe UI"
    fontSize: "ikon boyunun %62'si"
    fontWeight: 700
rounded:
  none: 0px
  sm: 4px
  md: 8px
  lg: 12px
spacing:
  1: 4px
  2: 8px
  3: 12px
  4: 16px
  5: 24px
  6: 32px
elevation:
  level-0: "none"
  level-1: "0 0 0 1px #26282a inset"
  level-5: "DWM sistem gölgesi (DWMWA_WINDOW_CORNER_PREFERENCE = yuvarlak)"
components:
  panel:
    backgroundColor: "{colors.canvas}"
    width: 380px
    padding: "{spacing.4}"
    rounded: "{rounded.lg}"
    elevation: "{elevation.level-5}"
  pool-block:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.md}"
    padding: "{spacing.3}"
    elevation: "{elevation.level-1}"
  bar:
    height: 6px
    rounded: "{rounded.sm}"
    track: "{colors.surface-raised}"
  button-ghost:
    textColor: "{colors.text-mute}"
    hover: "{colors.surface-raised}"
    rounded: "{rounded.sm}"
    padding: "{spacing.1} {spacing.2}"
---

## Overview

- **Karakter:** sakin, ölçülü, gösterge paneli gibi kesin.
- **Dünya:** Yapay zeka araçlarıyla çalışan birinin masaüstü; gün boyu Claude, Codex, Gemini, Copilot ve Meshy ile çalışırken "ne kadar kaldı, ne zaman yenilenir" sorusuna bir bakışta yanıt.
- **Anlar:** (1) Görev çubuğuna bakınca rakamı görmek. (2) Simgeye tıklayıp tek ekranda bütün pencereleri, sıfırlanma saatlerini ve gidişatı görmek.
- **İmza detayı:** Her limit çubuğunun üstünde ince dikey **zaman işareti**: pencerenin ne kadarının geçtiğini gösterir. Dolu kısım işareti geçtiyse "bu hızla sıfırlanmadan biter" demektir; işaret, rakamdan önce gidişatı anlatır.

## Colors

| Token | Değer | Kullanım |
|---|---|---|
| `canvas` | `#0d0d0e` | Panel zemini |
| `surface` | `#141516` | Havuz blokları |
| `surface-raised` | `#1b1c1e` | Çubuk izi, düğme üzerine gelince |
| `hairline` | `#26282a` | 1 px kenar ve ayraç |
| `text` / `text-mute` / `text-faint` | `#f2f2f3` / `#9c9c9d` / `#6a6b6c` | Başlık-rakam / ikincil bilgi / kaynak, yaş gibi küçük notlar |
| `ok` / `warn` / `bad` | `#59d499` / `#ffc533` / `#ff6161` | Kalan ≥ %50 / %20–50 / < %20; çubuk dolgusu ve tepsi rakamı |
| `unknown` | `#55575a` | Bayat, süresi geçmiş, ölçülemeyen değer: dolgu yok, "bilinmiyor" |
| `tick` | `#f2f2f3` | Zaman işareti (opaklık %70) |
| `claude` `codex` `gemini` `copilot` `meshy` | bkz. YAML | Havuz başlığının önündeki 8 px nokta, tepsi simgesindeki köşe noktası ve görev çubuğu halkasındaki 6 px nokta |

## Typography

| Token | Aile | Boyut / ağırlık | Kullanım |
|---|---|---|---|
| `title` | Segoe UI Variable Display | 15 / 600 | Panel başlığı "Kotam" |
| `section` | Segoe UI Variable Text | 13 / 600 | Havuz adı |
| `number` | Segoe UI Variable Display | 20 / 600, tablo rakamı | "%78" kalan değeri |
| `body` | Segoe UI Variable Text | 12 / 400 | Pencere adı, sıfırlanma, uyarılar |

Segoe UI Türkçe ğ ş İ ı karakterlerini çizer. Dosyalar: `C:\Windows\Fonts\SegUIVar.ttf`, yoksa `segoeui.ttf` / `segoeuib.ttf`. Rakamlar tek biçim: `%78 kaldı`, süre `3 sa 6 dk`, `5 gün 1 sa`, saat `02:40`, tarih `24 Ara 01:00`.

## Layout

- **Aralık ölçeği:** yalnız 4, 8, 12, 16, 24, 32 px.
- **Panel:** 380 px mantıksal genişlik, DPI ile ölçeklenir; yükseklik içeriğe göre, ekran çalışma alanının %85'ini aşarsa fare tekerleğiyle kayar.
- **Konum:** tepsi simgesinin yanında, görev çubuğu kenarına 12 px boşlukla; görev çubuğu hangi kenardaysa ona göre.
- **Ritim:** havuz blokları arası 8 px; blok içi satırlar arası 12 px; başlık ile ilk blok arası 16 px.

## Elevation

| Level | Gölge |
|---|---|
| 0 | yok |
| 1 | 1 px `hairline` iç kenar |
| 5 | yalnız panelin kendisi: Windows 11 DWM gölgesi ve yuvarlak köşe |

## Components

- **Havuz bloğu:** üst satır: renkli nokta + havuz adı (`section`) + plan etiketi (`body`, `text-mute`) + sağda mod etiketi (Tam / Dengeli / Eko, `body`; Tam `ok`, Dengeli `warn`, Eko `bad` renginde metin, kutu yok). Altında her pencere için bir satır.
- **Pencere satırı:** solda pencere adı (`body`, `text-mute`), sağda kalan (`number`). Altında 6 px çubuk: iz `surface-raised`, dolgu = kalan kısım (yazan rakamla aynı uzunluk), renk kalan eşiğine göre; zaman işareti 1 px × 10 px, eşit harcamada olması gereken kalanı (1 − geçen kesir) gösterir; dolgu işaretin solundaysa hızlı harcanıyor. En altta `body` `text-faint`: "Sıfırlanma 3 sa 6 dk sonra · 02:40".
- **Gidişat çizgisi:** havuzun en dar penceresi için son 24 saatin kalan % çizgisi, 24 px yüksek, 1.5 px çizgi `text-mute`, altı dolgusuz.
- **Uyarı satırı:** `warn` renginde küçük metin, ikon yok.
- **Alt bilgi:** "Güncellendi 23:41 · Yenile" (`button-ghost`), ölçülemeyen abonelikler için tek satır not.

### Görev çubuğu göstergesi

- Birincil görev çubuğunda, saat ve diğer üçüncü taraf göstergelerinin solunda şeffaf katmanlı pencere. Her seçili havuz için 18 px halka, 2.5 px yuvarlak uçlu çizgi ve ortada sağlayıcı token'ından 6 px nokta; öğeler arası 12 px, halka ile 12 px Segoe UI Variable Text (400, tablo rakamları) arasında 6 px.
- İz, tema metin renginin %22'si; yay 12 yönünden saat yönünde en dar geçerli pencerenin kalan oranını `ok`, `warn`, `bad` eşikleriyle gösterir. Bilinmeyende kesikli iz ve "?"; sınırsızda tam yay; yüzdesiz kredide tam iz ve kredi sayısı. Türkçe "%54", İngilizce "54%".
- Koyu sistem temasında metin #ffffff, açık temada #1a1a1a. Üzerine gelince 4 px yuvarlak vurgu (koyuda beyaz %8, açıkta siyah %6) ve havuzun tüm pencerelerini anlatan ipucu.
- Yeni ölçümde metin hedef değeri hemen gösterir; halka 450 ms `cubic-bezier(0.22,1,0.36,1)` ile kalan orana gider. Sol tık ayrıntı panelini göstergeye hizalar, sağ tık tepsi menüsünü açar. Yer daraldığında yalnız halkalar görünür; daha da daralırsa gösterge gizlenir.
- Tüm ölçüler DPI ile ölçeklenir. Katmanlı pencere için alfa önceden çarpılır ve gri tonlu kenar yumuşatma kullanılır.

## Do's and Don'ts

- Do: bilinmeyen değeri gri ve "bilinmiyor" göster; asla %0 veya %100 gibi çizme.
- Do: tablo rakamları, tek süre biçimi, sola hizalı metin.
- Do: renk yalnız durum (ok/warn/bad) ve sağlayıcı noktası için.
- Don't: gradyan, mor tonlar, parlama, kart üzerine gelince büyüme, nabız animasyonu.
- Don't: ünlem işareti, emoji, "Hoş geldin", rozet.
- Don't: Elevation tablosu dışında gölge; her bloğa farklı renk zemin.
- Don't: aynı genişlikte üç kutuyu yan yana dizmek; bloklar alt alta.
- Hareket: panel açılışında 200 ms opaklık ve görev çubuğu halkasında 450 ms kota geçişi.

## Referanslar

- **Raycast:** koyu yüzey merdiveni (#07080a → #101111 aralığına yakın), 1 px hairline kenar, küçük yarıçap, doygun renklerin yalnız küçük vurgularda kullanılması, ok/warn/bad tonları (#59d499, #ffc533, #ff6161).
- Yazı tipi Raycast'in Inter'i yerine Windows'un yerel Segoe UI Variable'ı: ekstra dosya yok, Türkçe tam.
