---
version: 4
name: "Kotam"
description: "Windows 11'in kendi parçası gibi görünen kota göstergesi: görev çubuğunda halkalar, tıklayınca sistem açılır penceresi (flyout) gibi akrilik bir panel, Fluent tipografi ve sistem vurgu rengi."
colors:
  # Koyu tema (Windows 11 WinUI tema kaynakları)
  dark-solid-base: "#202020"
  dark-card: "#FFFFFF0D"
  dark-card-stroke: "#0000001A"
  dark-footer: "#1C1C1C"
  dark-text-primary: "#FFFFFF"
  dark-text-secondary: "#FFFFFFC8"
  dark-text-tertiary: "#FFFFFF8B"
  dark-track: "#FFFFFF8B"
  dark-subtle-hover: "#FFFFFF0F"
  dark-success: "#6CCB5F"
  dark-caution: "#FCE100"
  dark-critical: "#FF99A4"
  dark-unknown: "#FFFFFF5D"
  dark-tooltip: "#2C2C2C"
  # Açık tema
  light-tooltip: "#F9F9F9"
  light-solid-base: "#F3F3F3"
  light-card: "#FFFFFFB3"
  light-card-stroke: "#0000000F"
  light-footer: "#EEEEEE"
  light-text-primary: "#000000E4"
  light-text-secondary: "#0000009E"
  light-text-tertiary: "#00000072"
  light-track: "#00000072"
  light-subtle-hover: "#0000000A"
  light-success: "#0F7B0F"
  light-caution: "#9D5D00"
  light-critical: "#C42B1C"
  light-unknown: "#00000037"
  # Vurgu: sistem vurgu rengi (HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent\AccentPalette);
  # koyu temada Light2, açık temada Dark1. Okunamazsa aşağıdaki varsayılan Windows mavisi.
  accent-dark-fallback: "#99EBFF"
  accent-light-fallback: "#005FB8"
typography:
  # Windows 11 tip rampası, Segoe UI Variable
  caption:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: 12px
    fontWeight: 400
    lineHeight: 16px
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: 14px
    fontWeight: 400
    lineHeight: 20px
  body-strong:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: 14px
    fontWeight: 600
    lineHeight: 20px
  value:
    fontFamily: "Segoe UI Variable Display, Segoe UI"
    fontSize: 20px
    fontWeight: 600
    lineHeight: 28px
    fontFeature: "tnum"
  icon:
    fontFamily: "Segoe Fluent Icons, Segoe MDL2 Assets"
    fontSize: 16px
rounded:
  control: 4px
  overlay: 8px
spacing:
  1: 4px
  2: 8px
  3: 12px
  4: 16px
  5: 24px
elevation:
  flyout: "DWM sistem gölgesi + 1 px sistem kenarı + yuvarlak köşe (DWMWCP_ROUND)"
  card: "1 px card-stroke kenar, gölge yok"
backdrop:
  flyout: "DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW (akrilik); desteklenmezse veya panel ön planı alamadıysa (etkin değilken DWM düz gri çizer) opak solid-base"
---

## Overview

- **Karakter:** sistemle bir, sakin, kesin.
- **Dünya:** Windows 11 masaüstü. Kullanıcı Kotam'ı ayrı bir uygulama olarak değil, saatin, sesin, pilin yanında duran bir sistem göstergesi olarak algılamalı.
- **Anlar:** (1) Görev çubuğuna bakınca halkaları görmek. (2) Tıklayınca ses veya pil açılır penceresi gibi akıcı açılan, akrilik zeminli panelde her aboneliği okumak.
- **İmza detayı:** Fluent ilerleme çubuğunun üstündeki ince **zaman işareti**: eşit harcamada olması gereken kalanı gösterir.
- **Şablon testi:** Panelin ekran görüntüsü Windows'un Hızlı Ayarlar veya ses açılır penceresinin yanına konunca aynı aileden görünmeli.

## Colors

Tema sistemden gelir: panel ve menüler `AppsUseLightTheme`, görev çubuğu göstergesi `SystemUsesLightTheme` değerine uyar; `WM_SETTINGCHANGE` ("ImmersiveColorSet") gelince yeniden okunur.

| Rol | Koyu | Açık | Kullanım |
|---|---|---|---|
| Zemin | akrilik / `#202020` | akrilik / `#F3F3F3` | Panelin kendisi (DWM akrilik; yoksa düz) |
| Kart | `#FFFFFF0D` | `#FFFFFFB3` | Abonelik kartı dolgusu |
| Kart kenarı | `#0000001A` | `#0000000F` | 1 px |
| Alt şerit | `#1C1C1C` | `#EEEEEE` | Paneldeki alt şerit (sistem açılır pencerelerindeki gibi) |
| Metin birincil / ikincil / üçüncül | `#FFFFFF` / `#FFFFFFC8` / `#FFFFFF8B` | `#000000E4` / `#0000009E` / `#00000072` | Değer ve başlık / pencere adı / sıfırlanma ve küçük notlar |
| Çubuk izi | `#FFFFFF8B` | `#00000072` | 1 px |
| Vurgu | sistem Light2 | sistem Dark1 | Paneldeki çubuk dolgusu (kalan ≥ %20) |
| Uyarı | `#FCE100` | `#9D5D00` | Kalan %10–20 (Windows pil göstergesi gibi yalnız gerçekten azken) |
| Kritik | `#FF99A4` | `#C42B1C` | Kalan < %10 |
| Başarı | `#6CCB5F` | `#0F7B0F` | Yalnız panelde ve tepsi simgesinde sınırsız durum; görev çubuğu göstergesinde kullanılmaz |
| Bilinmiyor | `#FFFFFF5D` | `#00000037` | Dolgusuz çubuk, "bilinmiyor" |
| Üzerine gelme | `#FFFFFF0F` | `#0000000A` | Düğme ve gösterge öğesi vurgusu |

**v4:** Sağlayıcı renkleri kaldırıldı. Windows'un kendi göstergeleri ve açılır pencereleri tek renklidir; renk yalnız sistem vurgu rengi ve gerçek uyarı/kritik durum içindir.

## Typography

Windows 11 tip rampası: `caption` 12/16, `body` 14/20, `body-strong` 14/20 600, `value` 20/28 600 tablo rakamı. Simgeler **Segoe Fluent Icons** (`C:\Windows\Fonts\SegoeIcons.ttf`; yoksa `segmdl2.ttf`): Yenile `E72C`, Ayarlar `E713`. Yazı tipi dosyası yoksa simge yerine kısa metin düğmesi. Rakam ve süre biçimi değişmez: `%78 kaldı`, `3 sa 6 dk`, `24 Ara 01:00`.

## Layout

- **Panel:** 360 px mantıksal genişlik (sistem açılır pencereleriyle aynı), DPI ile ölçeklenir. Kenar boşluğu 12 px. Kartlar arası 4 px (Ayarlar uygulamasındaki kart listeleri gibi). Kart iç boşluğu yatay 16 px, dikey 12 px. **Kısa ve sade (v3):** Hızlı Ayarlar gibi bir bakışta okunur; tipik 3–5 abonelikte kaydırmasız sığar (yaklaşık 420–520 px). Ayrıntı (gidişat çizgisi, ek kullanım, veri yaşı notları) varsayılan olarak gizli; karta tıklayınca o kart genişler (tek kart açık), 200 ms Fluent eğrisi.
- **Alt şerit:** 48 px yükseklik, `footer` rengi, üst kenarında 1 px kart kenarı rengi. Solda, panel kenarından 16 px içeride `caption` üçüncül "Güncellendi 01:34", sağda 32x32 simge düğmeleri: Yenile, Ayarlar (sağ tık menüsünü açar). Düğme üzerine gelince `subtle-hover`, köşe 4 px; ipuçları aşağıdaki İpucu (v3) bileşeni.
- **Konum (v3):** sistem açılır pencereleri gibi ekranın sağ kenarına yaslı: sağ kenar ekranın sağ kenarından 12 px içeride, alt kenar görev çubuğunun 12 px üstünde (görev çubuğu başka kenardaysa ona göre). Göstergenin üstüne ortalanmaz. Yükseklik çalışma alanının %70'ini aşarsa içerik kayar; kaydırma göstergesi Fluent ince çubuk (2 px, üzerine gelince 6 px), `text-tertiary`; fare panelin dışındayken gizli.
- **Ekran seçimi:** panel, onu açan öğenin (gösterge veya tepsi simgesi) bulunduğu ekranın çalışma alanında açılır; klavyeyle açılışta da aynı. Otomatik gizlenen görev çubuğunda çubuğun kenarı boş bırakılır.
- **Klavye:** panel açılınca odak paneldedir. Tab / Shift+Tab ve yukarı/aşağı oklar kartlar arasında, Home/End ilk/son karta gider; Enter veya Boşluk odaktaki kartı genişletir/daraltır; Esc paneli kapatır. Odak halkası: 2 px `text-primary`, 4 px köşe, öğenin 2 px dışında.
- **Aralık ölçeği:** 4, 8, 12, 16, 24.

## Elevation

| Seviye | Ne |
|---|---|
| Panel | DWM yuvarlak köşe (`DWMWCP_ROUND`, 8 px), DWM gölgesi, 1 px sistem kenarı. Elle gölge çizilmez. |
| Kart | Yalnız 1 px kenar; gölge yok. |

## Components

- **Panel (açılır pencere):** kenarlıksız `WS_POPUP`, `WS_EX_TOOLWINDOW` (görev çubuğunda düğme yok), katmanlı DEĞİL. `DwmExtendFrameIntoClientArea(-1)` + `DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW` + `DWMWA_USE_IMMERSIVE_DARK_MODE` temaya göre + `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`. İçerik önceden çarpılmış alfa ile çizilir; zemin saydam bırakılır ki akrilik görünsün. Akrilik desteklenmezse (Windows 10, saydamlık efektleri kapalı, pil tasarrufu) zemin `solid-base`. Odak kaybında kapanır.
- **Abonelik kartı (v3):** `card` dolgu, `card-stroke` kenar, 4 px köşe, Ayarlar uygulaması liste öğesi gibi. Üst satır: ad (`body`, renkli nokta yok), altında ikincil satır (`caption` üçüncül): "Max · Dengeli" (plan · tempo; tempo renksiz metin). Sağda en dar pencerenin kalanı `body-strong` "%82"; sağ kenarda 12 px ok simgesi (Segoe Fluent `E70D` kapalı / `E70E` açık), `text-secondary`. Kartın üzerine gelince `subtle-hover`.
- **Pencere satırı (v3):** kartın içinde, her pencere için tek satır: solda ad (`caption` ikincil; kartın sağlayıcı adıyla başlıyorsa o önek atılır: "Gemini 5 saatlik" → "5 saatlik"), sağda "%82" (`caption` ikincil) ve " · 4 sa 27 dk" (`caption` üçüncül), tablo rakamı. Bilinmeyen pencerede sağda yalnız "–" (`unknown`). Altında 4 px boşluk ve **Fluent ilerleme çubuğu** (WinUI ProgressBar): 1 px iz, üstünde 3 px yüksekliğinde yuvarlak uçlu dolgu (kalan oran; sistem vurgu rengi, yalnız kalan < %20 iken uyarı, < %10 iken kritik), zaman işareti 1 px x 5 px (dolgunun 1 px üstüne/altına taşar), birincil metin rengi %40; çubuğun uçlarına 2 px'ten yakınsa çizilmez. Bilinmeyen pencerede iz `unknown` renginde. Satırlar arası 10 px. Büyük `value` yazı tipi panelde kullanılmaz. Uyarılar (ör. "Etkin hesap doğrulanamadı") kart altında tek satır `caption` üçüncül; uyarı rengi yalnız gerçekten müdahale gerektiren durumda.
- **Gidişat çizgisi:** yalnız genişletilmiş kartta. "Son 24 saat" (`caption` üçüncül), 24 px yükseklik, 1.5 px `text-secondary` çizgi.
- **Sağ tık menüsü:** Windows'un kendi menüsü (Win32 `TrackPopupMenu`). Uygulama `SetPreferredAppMode(AllowDark)` (uxtheme sıra 135) ve `FlushMenuThemes` (136) ile sistem temasına uyar: koyu temada koyu, Windows 11 yuvarlak menü. Bu sıra numaralı çağrılar bulunamazsa sessizce atlanır.
- **İpucu (v3):** Windows 11 görev çubuğu ipuçları gibi: DWM yuvarlak köşe (`DWMWCP_ROUNDSMALL`) ve sistem gölgeli kendi küçük popup'ımız (`WS_POPUP`, `WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE|WS_EX_TOPMOST|WS_EX_TRANSPARENT`), zemin koyuda `#2C2C2C` / açıkta `#F9F9F9` opak, 1 px `card-stroke`, iç boşluk 8x6 px, `caption` birincil metin, en fazla 3 satır. Göstergenin üstünde ortalı, görev çubuğundan 8 px yukarıda. Eski kare Win32 ipucu kullanılmaz.
- **Görev çubuğu göstergesi (v4, tek renk):** saat ve diğer tepsi göstergelerinin (ör. BatteryHub fare/klavye pili) yanında, onlarla aynı aileden görünür. Her abonelik için 16 px halka: 1.5 px yuvarlak uçlu çizgi; iz görev çubuğu metin renginin %30'u; yay kalan oran (sınırsızda tam halka), **görev çubuğu metin renginde** (koyuda `#FFFFFF`, açıkta `#000000E4`), yalnız kalan < %20 iken uyarı, < %10 iken kritik rengi. Halkanın ortasında sağlayıcının baş harfi (C, X, G, P, M; özel sağlayıcıda adının ilk harfi), 8 px, 500, metin rengi. 6 px sonra `caption` boyunda yüzde, metin rengi. Bilinmeyen değer "?" değil "–" ve halka yalnız iz. Renkli nokta yok. Öğeler arası 12 px. Üzerine gelince 4 px köşeli `subtle-hover`. Yeni veride yay 450 ms yumuşak geçer.
- **Bildirimler:** Windows bildirimi (tepsi balonu, Windows 11 bildirim merkezinde görünür), uygulama adı "Kotam".

## Do's and Don'ts

- Do: sistem temasına, vurgu rengine ve saydamlık ayarına uy; elle renk sabitleme yalnız yukarıdaki yedekler için.
- Do: sistem menüsü, sistem gölgesi ve köşesi (DWM) kullan; ipucu Windows 11 görev çubuğu ipucu görünümünde (İpucu v3).
- Do: bilinmeyeni "bilinmiyor" ve dolgusuz göster; asla %0 veya %100 çizme.
- Do: tablo rakamları, tek süre biçimi.
- Don't: Raycast/koyu SaaS görünümü, elle çizilmiş gölge, kalın kenarlık, gradyan, parlama, nabız animasyonu, kart üzerine gelince büyüme.
- Don't: ünlem işareti, emoji, rozet, "Hoş geldin".
- Don't: sağlayıcıya özel renk (nokta, yay, çubuk); renk yalnız sistem vurgu rengi ve uyarı/kritik için.
- Don't: her zaman görünen kaydırma çubuğu; Fluent gibi yalnız fare paneldeyken görünür.
- Don't: başlık çubuğu, kapat düğmesi veya uygulama logosu panelin üstünde (sistem açılır pencerelerinde yok).
- Hareket: panel açılışı 250 ms, aşağıdan 16 px kayarak ve opaklıkla, `cubic-bezier(0.1, 0.9, 0.2, 1)` (Fluent yavaşlayan eğri); kapanış 120 ms opaklık. Görev çubuğu halkasında 450 ms geçiş. Başka animasyon yok.

## Referanslar

- **Windows 11 ses/pil/Hızlı Ayarlar açılır pencereleri:** akrilik zemin, 360 px genişlik, alt şerit ve simge düğmeleri, 8 px köşe, sistem gölgesi.
- **Windows 11 Ayarlar uygulaması:** 4 px köşeli kart listesi, kartlar arası 4 px, kart dolgusu ve kenar renkleri.
- **WinUI 3 tema kaynakları:** metin, kart, durum renkleri (`TextFillColor*`, `CardBackgroundFillColorDefault`, `SystemFillColorCaution/Critical/Success`), ProgressBar (1 px iz + 3 px gösterge), tip rampası.
- Önceki sürümün Raycast esintili koyu teması kullanıcı isteğiyle bırakıldı ("üçüncü parti uygulama gibi görünüyor, native Windows 11 gibi görünmeli", 2026-12-20). Eski dosya: `.raporlar/DESIGN-v1-yedek.md`.
