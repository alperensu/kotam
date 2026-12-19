Sen dış bir koordinatörün yönettiği, kapsamı sınırlı bir işçisin. Alt ajan başlatma. Kendi kod veya güvenlik incelemeni yapma. .env veya kimlik bilgisi dosyalarını okuma. Görevini yap, sonra raporla. Raporu Türkçe yaz.

## Hedef
`C:/Users/Alperen/Documents/kotam` içinde **Kotam** adlı, Windows 11 görev çubuğu tepsisinde çalışan, çok az kaynak harcayan yerel Rust uygulamasını baştan sona yaz. Uygulama kullanıcının yapay zeka aboneliklerinin (Claude, Codex, Antigravity/Gemini, Copilot, Meshy) kalan limitlerini tepsi simgelerinde rakamla, tıklayınca açılan ayrıntılı panelde de pencere pencere gösterir. Arayüz metinlerinin hepsi Türkçe.

## Bağlam
- Proje iskeleti hazır: `Cargo.toml` (bağımlılıklar önceden indirildi, ağ yok; `cargo` komutlarını `--offline` ile çalıştır), boş `src/main.rs`, `.gitignore`, **`DESIGN.md` (tasarımın tek kaynağı; renk, yazı, boşluk, bileşen, yapılmayacaklar listesi; harfiyen uy)**. Gerekirse Cargo.toml'a yalnız önbellekte bulunan crate'leri ekleyebilirsin; `windows` feature listesini genişletebilirsin.
- Derleme dizini: her komutta `CARGO_TARGET_DIR=C:/Users/Alperen/Documents/kotam/target`. Başka target dizini açmak yasak.
- **Desen kaynağı (yalnız oku, dokunma):** `C:/Users/Alperen/Documents/fisilti` aynı yığını kullanan çalışan bir uygulama: `src/tray.rs` (tray-icon + tiny-skia ile ikon), `src/overlay/mod.rs`, `src/overlay/render.rs`, `src/overlay/text.rs` (katmanlı pencere + tiny-skia + ab_glyph ile Türkçe metin çizimi, DPI), `src/main.rs` (tek örnek, günlük), `src/config.rs` (toml ayar), `src/sys.rs`. Bu desenleri uyarlayabilirsin.
- **Veri kaynağı:** `python -I C:/Users/Alperen/.claude/skills/maestro/scripts/limit.py --json --color never` (yaklaşık 6 sn sürer). Çıktı şekli (örnek, gerçek):
```json
{"claude":{"source":"...","windows":[{"name":"5-hour","used_percent":22.0,"resets_at":"2026-12-19T23:40:00+00:00","resets_in":"3h 6m","expired":false},{"name":"7-day","used_percent":48.0,...},{"name":"extra usage","used_percent":0.0,"resets_at":null,...}],"warnings":[],"plan":"max","age_minutes":0},
 "codex":{"windows":[{"name":"primary (5-hour)",...},{"name":"weekly (7-day)",...}],"warnings":["CodexBar snapshot unreadable; using session measurements (active account not verified)"],"age_minutes":28,"stale":false,"plan":"plus"},
 "antigravity":{"plan":"Google AI Pro","age_minutes":0,"stale":false,"windows":[{"name":"Gemini 5-hour",...},{"name":"Gemini 7-day",...}],"warnings":[]},
 "copilot":{"plan":"Student","windows":[{"name":"premium (monthly)","used_percent":70.0,"resets_at":"2027-01-01T00:00:00+00:00","remaining":60.0,"entitlement":200.0,"detail":"remaining 60/200",...}],...},
 "meshy":{"plan":"439/439 credits","age_minutes":null,"windows":[{"name":"credits used","used_percent":0.0,"resets_at":"...",...}],...}}
```
  Pencere adları değişebilir (ör. "Argon 7-day" bazen gelir); bilinmeyen havuz/pencere adlarını da göster. Tüm alanları isteğe bağlı ayrıştır; bir havuz eksik veya bozuksa yalnız o havuz "bilinmiyor" olur.

## Özellikler (hepsi gerçek ve çalışır olacak; sahte düğme, TODO, "yakında" yok)
1. **Veri çekme:** limit.py'yi `CREATE_NO_WINDOW` ile alt süreç olarak çalıştır (konsol penceresi asla görünmesin), 90 sn zaman aşımı, ayrı iş parçacığında; arayüzü bloklama. Python yolu ve limit.py yolu ayarlardan gelir (varsayılan: PATH'teki `python` ve yukarıdaki yol). Aralık ayarlanabilir: 2 / 5 / 10 / 15 dk, varsayılan 5. Panel açılınca, son veri 60 sn'den eskiyse yenile. Aynı anda tek çekim.
   - Uygulama kimlik bilgisi dosyası okumaz, anahtar/belirteç kaydetmez veya günlüğe yazmaz; limit.py çıktısının ham hâlini günlüğe yazma (yalnız havuz adı + yüzdeler).
2. **Bilinmeyen değer kuralı:** `stale: true`, `expired: true`, `resets_at` geçmişte, uyarılarda "stale" / "window expired" / "live fetch failed" geçen pencere, ya da havuzun bütün pencereleri tam 0 ise (ve havuz Meshy değilse) değer **bilinmiyor** sayılır: gri, dolgu yok, "bilinmiyor" yazısı, tepside "?". Asla %0 veya %100 gibi çizilmez. Codex'in "active account not verified" uyarısı panelde Türkçe uyarı satırı olarak görünür ("Etkin hesap doğrulanamadı; oturum ölçümü kullanılıyor"). Bilinen diğer uyarıları da Türkçeleştir, bilinmeyeni olduğu gibi göster.
3. **Tepsi simgeleri:** Ayarlarda seçilen her havuz için ayrı bir tepsi simgesi; varsayılan Claude, Codex, Gemini (Antigravity). Simge, o havuzun **en dar geçerli penceresinin kalan yüzdesini** (100 − used) rakamla gösterir; DESIGN.md: koyu kare zemin, rakam durum renginde (kalan ≥50 ok, 20–50 warn, <20 bad), sağ üst köşede 3–4 px sağlayıcı renkli nokta. Simge boyutunu `GetSystemMetrics(SM_CXSMICON)` ve DPI'ya göre üret (16/20/24/32), rakamlar okunaklı olsun. Kalan 100 ise rakam yerine dolu halka; bilinmiyorsa gri "?". İpucu metni (tooltip, 127 karakter sınırı): "Claude · 5 saat %78 (3 sa 6 dk) · Haftalık %52". Veri gelmeden ilk açılışta gri "…" simgesi.
4. **Panel (sol tık):** DESIGN.md'deki panel: katmanlı/yuvarlak köşeli kenarlıksız pencere, tiny-skia ile çizim, ab_glyph ile Segoe UI Variable (yoksa segoeui.ttf). Görev çubuğunun kenarına göre (SHAppBarMessage veya çalışma alanı farkı) tepsi tarafına yerleşir. Odak kaybı, Esc veya tekrar tıklama kapatır. **Kapatınca pencere ve çizim tamponları yok edilir** (boşta bellek düşük kalsın). İçerik:
   - Başlık "Kotam" + sağda "Güncellendi 23:41" ve tıklanabilir "Yenile" (çekim sürerken "Yenileniyor…").
   - Her havuz için blok (sabit sıra: Claude, Codex, Gemini, Copilot, Meshy, sonra bilinmeyenler): renkli nokta, Türkçe ad ("Claude", "Codex (ChatGPT)", "Gemini (Antigravity)", "Copilot", "Meshy 3B"), plan etiketi ("Max", "Plus", "Google AI Pro", "Student", "439/439 kredi"), sağda bütçe modu: pace = (kalan/100) ÷ (pencerede kalan süre / pencere uzunluğu), havuzun en kötü penceresi; ≥1.0 "Tam", 0.5–1.0 "Dengeli", <0.5 veya kullanılan ≥90 "Eko"; bilinmiyorsa "Dengeli?" Pencere uzunluğu: adında 5-hour → 5 sa, 7-day/weekly → 7 gün, monthly → resets_at'in bir ay öncesinden; çıkarılamazsa mod hesabına katılmaz.
   - Her pencere satırı: Türkçe ad ("5 saatlik", "Haftalık", "Ek kullanım", "Aylık premium", "Argon haftalık", "Kredi"); sağda "%78 kaldı" (`number`); 6 px çubuk (dolgu = kullanılan); **zaman işareti** = pencerenin geçen kısmı (uzunluk biliniyorsa); altında "Sıfırlanma 3 sa 6 dk sonra · 02:40" (yerel saat; 24 saatten uzaksa "24 Ara 01:00"). Copilot'ta ayrıca "60/200 istek kaldı". "extra usage" penceresi resets_at null ise yalnız "Ek kullanım %0 kullanıldı" kısa satırı, mod hesabına katılmaz.
   - Havuz bloğunun altında son 24 saatin, en dar pencere kalan % gidişat çizgisi (geçmişte en az 2 nokta varsa).
   - Uyarı satırları (warn rengi) ve havuz verisinin yaşı ("veri 28 dk önce" — age_minutes > 10 ise göster).
   - Alt bilgi: "Google Flow kredileri ölçülemiyor (okunabilir kaynak yok)" tek satır `text-faint`.
   - İçerik çalışma alanının %85'inden uzunsa fare tekerleğiyle kayar.
5. **Sağ tık menüsü** (tray-icon menüsü, Türkçe): "Ayrıntıları aç", "Şimdi yenile", alt menü "Tepside gösterilenler" (havuz başına onay kutusu; en az biri seçili kalmalı), alt menü "Yenileme aralığı" (2/5/10/15 dk, seçili olan işaretli), "Uyarı bildirimleri" (onay kutusu), "Windows açılınca başlat" (onay kutusu; HKCU\Software\Microsoft\Windows\CurrentVersion\Run, değer adı Kotam, exe'nin tırnaklı tam yolu; varsayılan KAPALI, yalnız kullanıcı seçince yazılır), "Ayar dosyasını aç", "Çıkış". Değişiklikler anında uygulanır ve ayar dosyasına yazılır.
6. **Bildirimler** (varsayılan açık): bir pencerenin kalanı %20'nin ve %10'un altına ilk düştüğünde, pencere başına sıfırlanma döngüsü başına bir kez; ve bir pencere sıfırlandığında (resets_at ileri atladı ve kullanılan belirgin düştü) "Claude 5 saatlik limit yenilendi". Tepsi balon bildirimi (NIF_INFO / tray-icon'un desteklediği yol, ya da Shell_NotifyIconW) yeterli. Bilinmeyen değerler bildirim tetiklemez. Durum yeniden başlatmada tekrar bildirim yağdırmasın diye kaydedilir.
7. **Geçmiş:** `%APPDATA%/Kotam/gecmis.jsonl`; her başarılı çekimde havuz/pencere başına {zaman, kullanılan, bilinmiyor mu} satırı; 7 günden eskiler açılışta ve günde bir budanır. Ayar: `%APPDATA%/Kotam/ayarlar.toml`. Günlük: `%APPDATA%/Kotam/kotam.log` (boyut sınırlı, 1 MB'ı aşınca sıfırla).
8. **Tek örnek** (adlandırılmış mutex; ikinci açılış sessizce çıkar). `#![windows_subsystem = "windows"]`. Per-monitor DPI v2 bildirimi (manifest veya SetProcessDpiAwarenessContext). Explorer yeniden başlarsa (TaskbarCreated mesajı) simgeler yeniden eklenir.
9. **Kaynak:** boşta CPU ~0 (zamanlayıcılar mesaj döngüsünde; meşgul bekleme yok), boşta özel bellek hedefi < 15 MB. Yazı tipini bir kez yükle; panel kapalıyken büyük tampon tutma.

## Kısıtlar
- YALNIZ `C:/Users/Alperen/Documents/kotam` içinde dosya oluştur/düzenle (`.raporlar/` dahil). `fisilti` ve `~/.claude` altını yalnız oku. `DESIGN.md`'yi değiştirme; yeni renk gerekirse raporda öner.
- Ağa çıkma, crate indirme. limit.py'yi değiştirme. Kayıt defterine test sırasında yazma (Run anahtarı kodunu birim testinde sahte arayüzle sına).
- Gerçek limit.py'yi testte çağırma; örnek JSON'larla test et. Örnek JSON dosyalarını `tests/ornekler/` altına koy.
- Gizli değer yok; kod içinde belirteç, anahtar yok.
- İlk kontrol noktası: `cargo build --offline` derleniyor ve ayrıştırma testleri geçiyor. Derleme 3 denemede düzelmezse dur ve raporla.

## Bitti sayılır
- `cargo fmt --check`, `cargo clippy --offline --release -- -D warnings`, `cargo test --offline`, `cargo build --offline --release` hepsi çıkış 0.
- Birim testleri en az şunları kapsar: JSON ayrıştırma (tam, eksik havuz, bozuk alan, bilinmeyen pencere adı), bilinmiyor kuralı (stale, expired, geçmiş resets_at, hepsi sıfır, uyarı metni), pace/mod hesabı, en dar pencere seçimi, Türkçe süre/saat biçimi, pencere uzunluğu çıkarımı, bildirim eşik ve sıfırlanma mantığı (tekrar etmeme dahil), geçmiş budama, ipucu metninin 127 karakteri aşmaması.
- Panel çizimini dosyaya döken bir hata ayıklama yolu: `kotam.exe --panel-png <yol> --ornek <json>` paneli verilen örnek veriyle PNG'ye çizer ve çıkar; `--simge-png <klasör> --ornek <json>` her havuz simgesini 16/24/32 px PNG olarak yazar. (Koordinatör görsel incelemeyi bunlarla yapacak; bu yollar normal çalışmayı etkilemez.) Bu PNG'leri `tests/ornekler/ornek-tam.json` ile üret ve `.raporlar/gorsel/` altına koy.
- `README.md` (Türkçe): ne yapar, kurulum (`cargo build --release`), ilk çalıştırma, Windows 11'de simgeyi görev çubuğunda kalıcı göstermek için "Ayarlar → Kişiselleştirme → Görev çubuğu → Diğer sistem tepsisi simgeleri → Kotam: Açık", ayar dosyası alanları, veri kaynağı ve ölçülemeyenler.
- Commit yapma (koordinatör yapar).

## Çıktı
Raporu `C:/Users/Alperen/Documents/kotam/.raporlar/yazim-1.md` dosyasına Türkçe yaz:
- Durum: Tamamlandı (iş bitti, kontroller sorun bulsa bile; sorunları Çıktı'da listele) ya da Engellendi (erişim, eksik girdi, kota).
- Çıktı: dosya listesi ve modül sorumlulukları, verdiğin tasarım kararları.
- Kanıt: çalıştırdığın komutlar ve sonuçları (test sayısı, clippy, release exe boyutu).
- Kalan iş: dürüstçe, eksik ya da denenmemiş her şey.
