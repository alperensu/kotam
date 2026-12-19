# Kotam

Kotam, Windows 11 sistem tepsisinde Claude, Codex (ChatGPT), Gemini (Antigravity), Copilot ve Meshy 3B aboneliklerinizin kalan kullanım limitlerini gösteren yerel bir Rust uygulamasıdır. Tepsi simgesinde havuzun en dar geçerli penceresinin kalan yüzdesi görünür. Halka tam kalan limiti, soru işareti bilinmeyen limiti, üç nokta ilk verinin beklenmesini ifade eder.

Simgeye sol tıklayınca tüm havuzları, pencere bazında kullanım ve sıfırlanma zamanlarını, bütçe modunu ve yeterli geçmiş varsa son 24 saatin gidişatını gösteren panel açılır. Çubukların dikey çizgisi pencerenin geçen zamanını gösterir. Panel uzunsa fare tekerleğiyle kaydırın. Esc veya odak kaybıyla panel kapanır.

## Kurulum ve ilk çalıştırma

Windows 11, Rust/Cargo ve mevcut Maestro limit ölçüm betiğiyle kullanılır.

```powershell
cargo build --release
.\target\release\kotam.exe
```

Bağımlılıkların yerel önbelleği hazırsa çevrimdışı derleme için `cargo build --offline --release` kullanılabilir. Kotam ilk açılışta ayar dosyasını oluşturur ve veri çekimini başlatır. Varsayılan tepsi simgeleri Claude, Codex ve Gemini'dir. Simgeleri görev çubuğunda kalıcı göstermek için **Ayarlar → Kişiselleştirme → Görev çubuğu → Diğer sistem tepsisi simgeleri → Kotam: Açık**. Windows her havuzun simgesini ayrı listeleyebilir.

Sağ tık menüsünden ayrıntıları açabilir, hemen yenileyebilir, tepsideki havuzları ve yenileme aralığını değiştirebilir veya uyarı bildirimlerini açıp kapatabilirsiniz. Windows ile otomatik başlatma varsayılan olarak kapalıdır. Menüden açıldığında Kotam'ın geçerli çalıştırılabilir dosyasının tam yolunu kullanıcıya ait Run kaydına yazar.

## Ayarlar ve geçmiş

`%APPDATA%\Kotam\ayarlar.toml` dosyası sağ tık menüsünden açılır. Python veya betik yolunu değiştirdikten sonra uygulamayı yeniden başlatın. Menü üzerinden yapılan değişiklikler hemen uygulanır.

| Alan | Varsayılan | Açıklama |
|---|---|---|
| `python` | `python` | PATH üzerinden bulunan Python veya tam yürütülebilir dosya yolu. |
| `limit_py` | Kullanıcı dizini altındaki `.claude/skills/maestro/scripts/limit.py` | Maestro ölçüm betiğinin yolu. |
| `aralik_dk` | `5` | 2, 5, 10 veya 15 dakika. |
| `tepside` | `["claude", "codex", "antigravity"]` | Tepside gösterilecek veri kaynağı havuz anahtarları. En az biri seçili olmalı. |
| `bildirimler` | `true` | Kalan limit %20 ve %10 altına düştüğünde ve limit yenilendiğinde uyarılar. |
| `windows_ile_baslat` | `false` | Menüyle yönetilen Windows başlangıcı. Geçerli kayıt esas alınır. |

Geçmiş `%APPDATA%\Kotam\gecmis.jsonl` dosyasında tutulur. Yedi günden eski satırlar açılışta ve günlük olarak budanır. Bildirim eşiklerinin tekrar etmemesi için `bildirimler.json` kullanılır. `kotam.log` 1 MiB ile sınırlıdır ve ham veri kaynağı yanıtını içermez.

## Veri kaynağı

Kotam arka planda şu komuta eşdeğer bir Python alt süreci çalıştırır:

```powershell
python -I C:/Users/Alperen/.claude/skills/maestro/scripts/limit.py --json --color never
```

Betik ve Python yolları ayarlanabilir. Kotam'ın kendisi kimlik bilgisi dosyalarını okumaz veya anahtarları saklamaz. Alt sürecin kendi kimlik doğrulaması ve veri kaynaklarına erişimi Maestro tarafından yönetilir.

Bayat, süresi dolmuş, eksik veya ölçülemeyen değerler gri olarak belirtilir. Etkin Codex hesabı doğrulanamıyorsa panelde bunun uyarısı görünür. Google Flow kredileri için okunabilir bir kaynak bulunmadığından ölçüm yapılamaz. Pencere uzunluğu çıkarılamayan limitlerin bütçe modu hesaplanamaz.

## Örnek veri ve çizim çıktısı

Canlı ölçüm yapmadan örnek JSON'dan PNG üretmek için:

```powershell
.\target\release\kotam.exe --panel-png .raporlar/gorsel/panel.png --ornek tests/ornekler/ornek-tam.json
.\target\release\kotam.exe --simge-png .raporlar/gorsel --ornek tests/ornekler/ornek-tam.json
```

Örnek dosyadaki `_ornek_zamani` yalnız çizim için sabit referans zamanıdır. `_ornek_gecmis` örnek gidişat verisini içerir. Örnek veriler kullanıcıya ait canlı limitleri temsil etmez.

Tepsi simgeleri 16, 24 ve 32 piksel boyutlarında yazılır. Çizim kipleri ayar, geçmiş, kayıt defteri veya canlı ölçüm betiğine dokunmadan çıkar.
