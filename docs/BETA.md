# Beta cu prietenii, fără costuri

Serverul rulează pe calculatorul tău, prietenii ajung la el prin Tailscale, iar instalatoarele le construiește GitHub. Nimic de aici nu se plătește.

- [1. Pornești serverul](#1-pornești-serverul)
- [2. Tailscale la tine](#2-tailscale-la-tine)
- [3. Inviți prietenii](#3-inviți-prietenii)
- [4. Le dai aplicația](#4-le-dai-aplicația)
- [5. Ce face fiecare prieten](#5-ce-face-fiecare-prieten)
- [Dacă nu merge](#dacă-nu-merge)
- [Mai târziu: Oracle Cloud Always Free](#mai-târziu-oracle-cloud-always-free)

## 1. Pornești serverul

Din folderul proiectului:

```bash
./scripts/start-server.sh
```

Prima dată compilează câteva minute. La final îți arată ce adresă scrii tu (`localhost`) și ce adresă dai prietenilor. Îl oprești cu Ctrl+C. Pe Mac ține calculatorul treaz cât rulează, dar **capacul trebuie să rămână deschis**.

Varianta cu Docker, care repornește singură odată cu Docker:

```bash
./scripts/start-server.sh --docker
```

| | Port | Pentru ce |
|---|---|---|
| TCP | 8080 | camere și sincronizare |
| UDP | 8090 | voce |

Datele (dispozitivele cunoscute și istoricul camerelor) stau în `data/`, respectiv în volumul Docker `natrix_data`. Camerele deschise stau doar în memorie: dacă repornești serverul, faceți o cameră nouă.

Dacă macOS întreabă, permite conexiunile de intrare pentru `natrix-server`.

## 2. Tailscale la tine

Tailscale face o rețea privată, criptată, între calculatoarele voastre. Nu deschizi porturi în router și nu ai nevoie de IP public.

1. Fă-ți cont și instalează aplicația de pe [tailscale.com/download](https://tailscale.com/download). Planul **Personal** e gratuit: cel mult 6 utilizatori în rețeaua ta, doar pentru uz personal ([detalii](https://tailscale.com/docs/account/manage-plans/free-plans-discounts), verificat în decembrie 2026).
2. Conectează-te în aplicație.
3. Repornește `./scripts/start-server.sh`: acum arată și adresa pentru prieteni, de forma `100.x.y.z`. O vezi și în meniul Tailscale. Nu se schimbă de la o zi la alta.

## 3. Inviți prietenii

Sunt două căi. Prima e mai potrivită: prietenii văd **doar** calculatorul cu serverul.

### A. Le dai acces doar la calculatorul cu serverul (recomandat)

1. Deschide [login.tailscale.com/admin/machines](https://login.tailscale.com/admin/machines).
2. La calculatorul tău, apasă **⋯ → Share**.
3. Copiază linkul și trimite-l prietenului. Poți alege unul folosibil de mai multe ori, pentru tot grupul. Un link nefolosit expiră în 30 de zile.
4. Prietenul îl deschide, intră cu contul lui Tailscale (gratuit) și acceptă.

Accesul se retrage tot de acolo. [Documentația Tailscale](https://tailscale.com/docs/features/sharing)

### B. Îi inviți în rețeaua ta (tailnet)

1. Deschide [login.tailscale.com/admin/users](https://login.tailscale.com/admin/users) → **Invite users**.
2. Trimite linkul. Prietenul îl acceptă și se conectează în aplicația Tailscale alegând rețeaua ta.

Fiecare prieten ocupă unul din cele 6 locuri gratuite și, cu regulile implicite, vă vedeți între voi toate calculatoarele din rețea. [Documentația Tailscale](https://tailscale.com/docs/features/sharing/how-to/invite-any-user)

### Ce adresă scriu în Natrix

Adresa ta Tailscale, atât: `100.x.y.z`. Portul îl pune aplicația (dacă ai schimbat `NATRIX_PORT`, scriu `100.x.y.z:PORT`).

## 4. Le dai aplicația

1. Pe GitHub: **Actions → Beta → Run workflow**. Durează 10–20 de minute.
2. Pe pagina rulării, jos, la **Artifacts**, descarci `Natrix-windows` și `Natrix-macos` (ai nevoie de contul tău GitHub) și le trimiți prietenilor. Fișierele se șterg de pe GitHub după 30 de zile.

Pe Mac-ul tău poți construi și local: `npm run tauri build -- --bundles dmg`.

Toți trebuie să aveți versiuni potrivite. Dacă aplicația spune că versiunile diferă, reconstruiește și aplicația, și serverul din același cod.

## 5. Ce face fiecare prieten

Textul de mai jos se poate trimite ca atare.

> 1. Instalează Tailscale de pe tailscale.com/download, conectează-te și acceptă linkul de la mine.
> 2. Instalează Natrix din fișierul trimis.
>    - **Windows:** apare „Windows protected your PC”, pentru că aplicația nu e semnată (semnătura costă). Apasă **More info → Run anyway**.
>    - **Mac:** trage Natrix în Applications și deschide-l. Mac-ul îl refuză prima dată. Mergi la **Configurări sistem → Intimitate și securitate**, coboară și apasă **Deschide oricum**.
> 3. Urmează pașii din aplicație: nume, folderul cu muzică, căști și microfon. La server scrii adresa mea: `100.x.y.z`.
> 4. Apasă pe linkul de invitație pe care ți-l trimit sau scrie codul de 6 caractere în **Camere**.
>
> Fiecare ascultă copia lui a pieselor, deci ai nevoie și tu de fișiere. Ce nu ai apare cu „Lipsește la tine”.

Dacă Mac-ul spune că aplicația e „deteriorată” și nu oferă **Deschide oricum**, din Terminal:

```bash
xattr -dr com.apple.quarantine /Applications/Natrix.app
```

Linkul `natrix://join/<cod>` și codul QR deschid Natrix direct în cameră, pe un calculator pe care e instalat. Pe telefon nu au încă ce deschide. Linkul nu conține adresa serverului, deci pasul 3 rămâne necesar, o singură dată.

## Dacă nu merge

| Ce vezi | De ce | Ce faci |
|---|---|---|
| „Nu ajung la 100.x.y.z” | Tailscale e oprit la unul dintre voi, sau invitația nu e acceptată | Verificați că amândoi sunteți conectați. Din Terminal: `tailscale ping 100.x.y.z` |
| „…serverul Natrix nu e pornit acolo” | Calculatorul tău răspunde, serverul nu | Pornește `./scripts/start-server.sh` |
| „Nu găsesc adresa” | E scrisă greșit | Se copiază din Tailscale, fără spații |
| „Nu există camera …” | Cod greșit, sau camera s-a închis | Creează una nouă și trimite linkul ei |
| Muzica merge, vocea nu | Un firewall blochează UDP 8090 la tine | Permite `natrix-server` în firewall |
| „Natrix nu are voie la microfon” | Permisiune refuzată | Butonul **Deschide setările**, apoi repornești Natrix |
| Adresa ta nu merge doar la un prieten | Tailscale i-a dat alt număr pentru calculatorul tău | Scrie adresa pe care o vede **el** în aplicația lui Tailscale |

Pentru orice altceva: **Setări → Despre → Exportă jurnalul pentru bug report**. Fișierul nu conține numele sau token-ul, dar conține adresa serverului, codurile camerelor și numele pieselor, deci nu-l pune pe un site public fără să te uiți prin el.

## Mai târziu: Oracle Cloud Always Free

Când vrei ca serverul să meargă și cu laptopul închis, îl poți muta pe o mașină virtuală gratuită. Tailscale rămâne: așa nu deschizi nimic spre internet și nu ai nevoie de domeniu sau certificate.

De știut înainte:

- Contul cere un card pentru verificare. Rămâi pe **Always Free** și nu treci la plata după consum.
- Limitele s-au micșorat în 2026. [InfoQ](https://infoq.com/news/2026/07/oracle-cloud-free-tier-limits/) scrie de cel mult 2 OCPU și 12 GB RAM pentru mașinile ARM (A1), iar ce depășește poate fi oprit. Verifică întâi [pagina oficială](https://docs.oracle.com/en-us/iaas/Content/FreeTier/resourceref.htm). Pentru Natrix ajung 1 OCPU și 6 GB.
- Oracle poate recupera mașinile considerate inactive (sub 20% CPU, rețea și memorie timp de 7 zile). Serverul Natrix consumă foarte puțin, deci i se poate întâmpla. Nu ține acolo nimic ce nu poți reface.

Pașii:

1. Creează o instanță **VM.Standard.A1.Flex** cu Ubuntu, marcată *Always Free eligible*, și adaugă-ți cheia SSH.
2. Conectează-te prin SSH și instalează uneltele:

   ```bash
   curl -fsSL https://get.docker.com | sh
   curl -fsSL https://tailscale.com/install.sh | sh
   sudo tailscale up
   ```

3. Pornește serverul:

   ```bash
   git clone https://github.com/BuruianBogdan/Natrix.git && cd Natrix
   sudo ./scripts/start-server.sh --docker
   ```

4. Dă prietenilor acces la mașina asta (pasul 3A) și noua adresă `100.x.y.z`. O schimbă din **Camere → Server → schimbă**.

În regulile de rețea Oracle lași deschis doar SSH. Porturile 8080 și 8090 nu trebuie deschise: traficul vine prin Tailscale.
