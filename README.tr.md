<div align="center">

<img src="assets/diskscope.png" width="96" alt="DiskScope simgesi">

# DiskScope

**Diskini neyin doldurduğunu gör, güvenle temizle.**

Windows için Rust ile yazılmış hızlı bir disk alanı analiz programı.

![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust](https://img.shields.io/badge/Rust-2024-B7410E)
[![Lisans: MIT](https://img.shields.io/badge/Lisans-MIT-00A888)](LICENSE)

[English](README.md)

</div>

![C:\Windows klasörünün haritasını gösteren Genel Bakış sayfası](assets/screenshots/overview-tr.png)

## Özellikler

- **Disk haritası.** Büyük kutu çok yer kaplar. Klasöre tıklayınca içine girersin.
- **Büyük dosya ve klasörler**: arama, sıralama ve en küçük boyut seçimi.
- **Dosya türleri**: yeri video mu, oyun mu, arşiv mi kaplıyor görürsün.
- **Kopya bulucu**: dosyaların yalnızca adına değil, içeriğine bakar.
- **Güvenli silme**: Seçtiğin öğe, sen onaylayınca Geri Dönüşüm Kutusu'na gider.
- **Rapor**: JSON, CSV veya metin.
- **Türkçe ve İngilizce** arayüz.
- Betikler ve uzak bağlantılar için **komut satırı ve terminal arayüzü** (İngilizce).

DiskScope kendiliğinden hiçbir şey silmez ve ağ üzerinden veri göndermez.

## Kurulum

Şimdilik hazır indirme yok, programı bir kez derlemen gerekiyor. Bunun için
[Rust](https://rustup.rs) ve Visual Studio C++ derleme araçları lazım.

```
git clone https://github.com/bbendivar/diskscope.git
cd diskscope
cargo build --release
```

Program `target\release\diskscope-gui.exe` dosyasıdır. İstediğin yere kopyalayıp
çalıştırabilirsin; kurulum veya yönetici izni istemez.

## Kullanım

1. Bir sürücüye tıkla ya da **Klasör seç** düğmesini kullan.
2. **Genel Bakış** sayfasındaki haritadan yer kaplayan klasörlere in.
3. Silmek istediğin öğenin yanındaki çöp kutusuna bas ve onayla.
4. Yerin gerçekten açılması için Geri Dönüşüm Kutusu'nu boşalt.

Sonuçlar program kapanana kadar durur; yalnızca **Yeniden tara** yeni tarama başlatır.

| Tuş | İşlev |
| --- | --- |
| F5 | Yeniden tara |
| Esc | Taramayı iptal et |
| Backspace | Bir üst klasöre çık |

### Silinemeyenler

DiskScope Windows'un kendi dosyalarını, sürücü köklerini, kullanıcı klasörünün
kendisini ve bağlantıları silmez. Kopya Dosyalar sayfasında son kopyayı da korur.
Ağ sürücüleri ve USB bellekler gibi Geri Dönüşüm Kutusu olmayan yerlerde silme yapmaz.

## Bilmende fayda var

- Boyutlar dosya uzunluğudur; sıkıştırılmış dosyalar diskte daha az yer kaplayabilir.
- Yönetici izni olmadan bazı sistem klasörleri okunamaz. Bunlar **Okunamayanlar**
  sayfasında listelenir.
- Yalnızca bulutta duran OneDrive dosyaları kopya aramasında atlanır, böylece indirilmez.

Komut satırı, raporlar, ayarlar ve ölçümler [İngilizce README](README.md) dosyasında.

## Lisans

[MIT](LICENSE)
