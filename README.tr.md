# Kotam

[English](README.md)

Kotam, yapay zeka aboneliklerinin kalan limitlerini, sıfırlanma zamanlarını ve son 24 saatin limit geçmişini gösteren hafif bir Windows 11 tepsi uygulamasıdır. Kurulu sağlayıcılar bağımsız aralıklarla yenilenir. Panel, Windows Hızlı Ayarlar gibi kısa ve sağa yaslı bir açılır penceredir: her abonelik plan, tempo ve kalan yüzdeyle kompakt bir kart olarak görünür; her pencerede ilerleme çubuğu ve eşit harcamada olması gereken kalanı işaretleyen çizgi bulunur.

![Kotam Türkçe panel](docs/panel.png)

Bir kartı genişletmek için karta tıklayın (ya da Tab ile gidip Enter veya Boşluk'a basın): sıfırlanma zamanları, istek sayıları, ek kullanım, uyarılar ve son 24 saat görünür. Aynı anda tek kart açıktır.

![Kotam paneli, genişletilmiş kart](docs/panel-expanded.png)

![Kotam tepsi simgeleri](docs/icons.png)

[Açık tema tepsi simgeleri](docs/icons-light.png).

Ekran görüntülerindeki ölçümler ve geçmiş örnek verilerdir. Panel önizlemelerinde düz yedek zemin kullanılır. Desteklenen Windows 11 sistemlerinde canlı panel sistem akriliğini kullanır; ön planda değilken düz zemin kullanır. [Açık tema paneli](docs/panel-light.png) · [İngilizce panel](docs/panel-en.png).

## Görev çubuğu göstergesi (Taskbar widget)

Gösterge, birincil Windows 11 görev çubuğunda bildirim alanının hemen solunda görünür. Seçili her aboneliğin, ortasında sağlayıcının baş harfi olan tek renkli bir halkası (en dar geçerli kotanın kalanını gösterir) ve yüzde ya da kredi bakiyesi bulunur. Halka görev çubuğu metin rengindedir; yalnız kalan %20'nin altına inince uyarı, %10'un altına inince kritik rengine döner. Üzerine gelince kısa bir gecikmeyle Windows 11 tarzı bir ipucu sıfırlanma sürelerini gösterir; sol tık ayrıntı panelini açıp kapatır, sağ tık tepsi menüsünü açar. DPI ve sistem temasına uyum sağlar; yer daraldığında yalnız halkalar görünür.

![Kotam görev çubuğu göstergesi (sahte örnek veri)](docs/taskbar.png)

[Açık tema göstergesi](docs/taskbar-light.png).

Kotam menüsünden göstergeyi açıp kapatabilir ve abonelikleri seçebilirsiniz. Varsayılan olarak algılanan en fazla üç abonelik seçilir. Gösterge oluşturulamazsa kota simgeleri tepside gösterilir. Kotam logosu menüye ve çıkış komutuna erişim sağlar. Gösterge yalnız birincil ekranı destekler. Çok sayıda uygulama açıkken görev düğmelerine yer bırakmak için sıkışık moda geçebilir veya gizlenebilir. Kapatmak için `gorev_cubugu = false` ayarını kullanın. Eski kullanıcılar, gösterge açıkken yinelenen kota simgelerini önlemek için `tepside = []` ayarını kullanabilir.

Görev çubuğuna bağlanmadan sahte JSON verisinden tanı görseli oluşturmak için:

```powershell
./kotam.exe --gosterge-png ./taskbar.png --ornek tests/ornekler/gosterge.json --dil tr
```

Komut 1x ve @1.5x PNG dosyalarını yazar. Açık tema için `--acik` ekleyin. Bu seçenek `--panel-png` ve `--simge-png` için de geçerlidir. `--panel-png` ayrıca bir kartı genişletilmiş çizmek için `--genislet <havuz anahtarı>` (ör. `--genislet codex`) seçeneğini kabul eder.

## Desteklenen sağlayıcılar

| Sağlayıcı | Algılama ve veri kaynağı | En kısa yenileme |
| --- | --- | --- |
| Claude Code | Yerel kurulum dizini veya kimlik/önbellek dosyası. `%USERPROFILE%/.claude/.credentials.json` içindeki OAuth belirtecini ve abonelik türünü okur; OAuth beta başlığıyla `GET https://api.anthropic.com/api/oauth/usage` çağırır. Yedek kaynak `%USERPROFILE%/.claude.json` → `cachedUsageUtilization`. 45 dakikayı aşan önbellek bilinmiyor sayılır. Süresi dolan belirteci yenilemez. HTTP 429 denemeleri `Retry-After` değerine göre 15 dakika ile 2 saat arasında erteler. Beklerken taze bir `.claude.json` önbelleği tercih edilir; yoksa son geçerli ölçüm en çok 45 dakika korunur. | 3 dk |
| Codex | `$CODEX_HOME` (varsayılan `%USERPROFILE%/.codex`) veya CodexBar anlık görüntüsü. Önce `%APPDATA%/CodexBar/codex-accounts/snapshots.json`, sonra son değiştirilmiş 40 `sessions/**/*.jsonl` dosyasındaki en yeni tarihli ana limit olayı. Ağ çağrısı yok. 45 dakikayı aşan ölçümler bilinmiyor sayılır. Birden fazla CodexBar hesabı varsa seçim gerekir. | Genel aralık |
| Antigravity | PATH'te veya `%LOCALAPPDATA%/agy/bin/agy.exe` konumunda agy. `agy -p /usage --output-format json` komutunu 30 saniye zaman aşımıyla çalıştırır. Model turu/belirteci tüketmeyen başarılı limit komutu yanıtlarını kabul eder. | 5 dk |
| GitHub Copilot | PATH'te `gh.exe`. Etkin veya ayarlanan GitHub CLI hesabıyla `gh api copilot_internal/user --hostname github.com` çağırır; premium istek hakkı, kalan, sıfırlanma tarihi ve planı okur. Toplam zaman aşımı 20 saniyedir. | 10 dk |
| Meshy | `MESHY_API_KEY` ortam değişkeni, ardından `%USERPROFILE%/.claude.json` → `mcpServers.meshy.env.MESHY_API_KEY`. `GET https://api.meshy.ai/openapi/v1/balance` çağırır. Kalan kredileri, aylık hak ayarlanmışsa veya API tarafından sağlanıyorsa yüzdeyi gösterir. | 10 dk |
| Özel komut | Kullanıcı ayarlı çalıştırılabilir dosya ve argümanlar. Standart çıktıdaki JSON'u 30 saniye zaman aşımıyla okur. | Ayarlanan aralık (en az 1 dk) |

**Gayriresmî uygulama. Değişebilen, belgelenmemiş uç noktaları kullanır.** Kotam sağlayıcılardan bağımsızdır. Ölçümlerin kullanılabilirliği sağlayıcıların API'lerine ve yerel araçlarına bağlıdır.

## Kurulum

Deponun Releases sayfasından `kotam.exe` ve SHA-256 sağlama dosyasını indirin. Exe'yi çalıştırın. Windows 11'de simgeleri görünür tutmak için **Ayarlar → Kişiselleştirme → Görev Çubuğu → Diğer sistem tepsisi simgeleri** bölümünden Kotam simgelerini etkinleştirin. Gizli simgeler alanından tepsiye sürüklemek de mümkündür.

Kaynaktan derlemek için Rust (stable, MSVC), C++ ile masaüstü geliştirme iş yüküyle Visual Studio Build Tools ve Windows SDK kurun.

```powershell
cargo build --release
./target/release/kotam.exe
```

## Gizlilik

Telemetri veya hesap sunucusu yoktur. Kullanım verileri ve geçmiş bilgisayarınızda kalır. Claude ve Meshy kimlik verileri bellekte kendi HTTPS uç noktaları için kullanılır; yönlendirmeler kapalıdır. Copilot, github.com için GitHub CLI kimlik doğrulamasını, Antigravity ise kendi CLI kimlik doğrulamasını kullanır. Kotam kimlik dosyalarını salt okunur açar; belirteçleri, API anahtarlarını ve HTTP hata gövdelerini günlüğe veya geçmişe yazmaz. Özel komutlar sizin izinlerinizle çalışır ve kendi ağ erişimine sahip olabilir.

Ayarlar, limit ölçümlerinin en fazla yedi günlük geçmişi (okuma ve budama en yeni 16 MiB ile sınırlıdır), bildirim durumu ve günlükler `%APPDATA%/Kotam/` altındadır. Ayar dosyası tepsi menüsünden açılabilir.

## Güvenlik

Ayar dosyası özel sağlayıcılar aracılığıyla komut çalıştırabilir. Alt süreçler kullanıcı ortamını devralır; `TOKEN`, `API_KEY`, `SECRET` ile adı `_TOKEN`, `_API_KEY`, `_SECRET`, `_ACCESS_KEY` veya `_PRIVATE_KEY` ile biten tüm değişkenler büyük/küçük harf ayrımı yapılmadan özel komutların, `agy` ve `gh` ortamından çıkarılır. GitHub CLI için ayrıca `GH_HOST` kaldırılır ve yalnız açıkça seçilen hesap için yeni `GH_TOKEN` verilir. Yalnız güvendiğiniz komutları ekleyin. Claude ve Meshy HTTP istekleri doğrudan TLS bağlantısı kullanır; ortam vekil sunucu ayarları devralınmaz.

Gösterge, Explorer görev çubuğuna (`Shell_TrayWnd`) alt pencere olarak bağlanır ve girdi kuyruğunu paylaşır. Dosya işlemleri, sağlayıcı algılama, ağ istekleri, süreç başlatma ve UI Automation sorguları ana arayüz iş parçacığının yanıt verebilmesi için arka planda çalışır. Bu bütünleştirmeyi `gorev_cubugu = false` ile kapatabilirsiniz.

## Ayarlar

`%APPDATA%/Kotam/ayarlar.toml` ilk açılışta tüm ayarları ve İngilizce yorumlarıyla oluşturulur. Menüden yapılan değişikliklerde belgelenmiş ayarlar ve yorumlar korunur. Elle yapılan değişiklikler sonraki yenilemede uygulanır. Kotam çalışırken elle düzenleme dosyayı okunamaz bırakırsa son geçerli ayarlar kullanılmaya devam eder ve bir uyarı gösterilir (bildirimler açıksa tepsi bildirimi, kapalıysa panelin üstünde); dosya taşınmaz veya yeniden yazılmaz. Başlangıçta okunamayan (veya 1 MiB'tan büyük) dosya `ayarlar.toml.bozuk-*` olarak yedeklenir (en yeni beş yedek tutulur) ve varsayılanlar yazılır. Arayüz Türkçe ve İngilizcedir. Ayar anahtarları Türkçe olarak korunmuştur.

| Anahtar | Anlamı |
| --- | --- |
| `dil` | `"otomatik"` (Windows arayüz dili), `"tr"` veya `"en"`. |
| `aralik_dk` | Genel yenileme aralığı, dakika: 2, 5, 10 veya 15 (varsayılan 5). Elle yenilemede de sağlayıcı alt sınırları geçerlidir. |
| `gorev_cubugu` | Gömülü görev çubuğu göstergesi (varsayılan true). |
| `gorev_cubugu_havuzlar` | Göstergede gösterilen havuzlar. Varsayılan algılanan en fazla üç sağlayıcı: `claude`, `codex`, `antigravity`, `copilot`, `meshy`, ardından özel komutlar. Boş liste algılanan havuzlardan otomatik seçim yapar. |
| `tepside` | Tepside ayrı simge gösterilecek havuzlar (varsayılan boş liste). Önceden seçilmiş havuzlar korunur. |
| `bildirimler` | Limit bildirimlerini ve tepsi balonlarını etkinleştirir (varsayılan false). Açmak için `true` yazın veya tepsi menüsünde "Uyarı bildirimleri" öğesini işaretleyin. Kapalıyken hiç balon gösterilmez; uygulama uyarıları (ayar sorunları, gösterge yedeği) panelin en üstünde görünür. |
| `windows_ile_baslat` | Windows ile başlatma; tepsi menüsünden yönetilir. |
| `copilot_gh_kullanici` | İsteğe bağlı GitHub CLI hesabı. Boşsa etkin hesap. |
| `codex_hesap` | İsteğe bağlı CodexBar hesap kimliği. Boşsa otomatik seçim yapılır. Seçildiğinde hesapsız oturum yedeği kullanılmaz. |
| `meshy_aylik_kredi` | Pozitif aylık kredi hakkı. Varsayılan 0, API aylık hakkını sağlıyorsa onu kullanır; aksi halde yalnız kalan krediyi gösterir. |
| `[[ozel]]` | İsteğe bağlı özel sağlayıcılar (varsayılan yok). |

### Özel komutlar

Her komut `ad` (havuz adı), `komut` (çalıştırılabilir dosya ve ayrı argümanlar) ve `aralik_dk` (en kısa aralık) alanlarını kullanır. Tam EXE yolu veya PATH'teki EXE kullanın. Çıktı UTF-8 JSON olmalıdır.

```json
{"plan":"Örnek","windows":[{"name":"Oturum","used_percent":25,"resets_at":"2026-12-24T01:00:00Z","length_minutes":300}],"warnings":[]}
```

Tarih saat dilimi içeren ISO 8601 biçimindedir. Yüzde yoksa bilinmiyor kabul edilir; pencere uzunluğu veya sıfırlanma tarihi eksikse zaman işareti gizlenir. `{"claude": {...}, "codex": {...}}` gibi çok havuzlu nesne de desteklenir. Çakışan veya ayrılmış komut adlarına `ozel:` öneki ve gerekirse sayısal son ek verilir. Çok havuzlu çıktılar komuta özgü anahtar kullanır. En fazla 20 özel havuz gösterilir. Komut adları ve çok havuzlu çıktıdaki her havuz anahtarı 80 karakterle sınırlıdır.

`--json` destekleyen mevcut bir `limit.py` betiğini isteğe bağlı kullanmak için varsayılan `ozel = []` satırını aşağıdakiyle değiştirin.

```toml
[[ozel]]
ad = "Limit betiği"
komut = ["python.exe", "-I", "D:/tools/limit.py", "--json", "--color", "never"]
aralik_dk = 10
```

Yalnız güvendiğiniz çalıştırılabilir dosyaları ayarlayın. Çıktıda limit verileri ve güvenli arayüz metinleri kullanın.

## Sorun giderme

Copilot kotası bulunamazsa `copilot_gh_kullanici` ile GitHub CLI hesabını seçin. CLI isteği başarısızsa `gh auth status` ile oturumu kontrol edin.

Algılanan sağlayıcılardan gerçek ölçümlerle panelin ve ayarlı tepsi simgelerinin tanı görsellerini oluşturun.

```powershell
./kotam.exe --canli-png ./tani/panel.png --dil tr
```

İsteğe bağlı `--dil tr|en` ayarlı dili geçersiz kılar. Komut normal sağlayıcı kimlik doğrulaması ve istekleriyle bir kez ölçüm alır, paneli ve aynı klasöre `simge-<havuz>-32.png` dosyalarını kaydeder, geçmişi veya bildirim durumunu güncellemeden çıkar. Görseller canlı kota bilgileri içerir.

## Katkı

Geliştirme ve sağlayıcı testleri için [CONTRIBUTING.md](CONTRIBUTING.md). [MIT](LICENSE) lisansı ile dağıtılır.
