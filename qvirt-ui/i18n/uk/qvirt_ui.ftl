app-title = QVirt
# The main window's title with a machine selected.
window-title = { $name } [{ $state }] - QVirt
no-machines = Віртуальних машин ще немає
new-machine = Нова машина
choose-machine = Виберіть машину
loading = Завантаження...
unknown = Невідомо

## Розділи

section-overview = Огляд
section-screen = Екран
section-log = Журнал
section-settings = Налаштування
group-general = Загальне
group-system = Система
group-storage = Сховище
group-devices = Пристрої
# The line under a machine's name in the list and in the Overview.
machine-summary = { $state }, { $os }
settings-unsaved = Є незбережені зміни.
eject = Вийняти
field-icon = Значок
icons-systems = Системи
icons-services = Сервіси
icons-software = Програми
icons-other = Інше
icon-web = Веб
icon-mail = Пошта
icon-files = Файли
icon-storage = Сховище
icon-printing = Друк
icon-network = Мережа
icon-security = Безпека
icon-monitoring = Моніторинг
icon-utilities = Утиліти
icon-computer = Компʼютер
icon-server = Сервер
icon-games = Ігри
icon-development = Розробка
icon-terminal = Термінал
icon-multimedia = Мультимедіа
icon-office = Офіс
icon-graphics = Графіка
icon-science = Наука
on = Увімкнено
off = Вимкнено
settings-hint-running = Машина працює: змінюються лише назва, значок, образ ISO, переспрямування портів, кабель, запис трафіку, гостьовий агент і USB-пристрої хоста. Щоб змінити решту, вимкніть машину.
settings-hint-saved = Стан машини збережено: змінюються лише назва, значок, переспрямування портів, кабель, запис трафіку, гостьовий агент і USB-пристрої хоста. Щоб змінити решту, запустіть машину або скиньте збережений стан.
settings-disk-shrink = Диск можна лише збільшити.
settings-group-bad = Назва групи містить керівний символ або довша за 64 символи.

## Машина

state-running = Працює
state-stopped = Вимкнена
state-paused = На паузі
state-saved = Стан збережено
start = Запустити
resume = Продовжити
pause = Пауза
save-state = Зберегти стан
discard-state = Скинути збережений стан
shutdown = Вимкнути
power-off = Вимкнути живлення
delete = Видалити
delete-title = Видалити { $name }?
delete-body = Машину буде видалено разом із диском. Цю дію не можна скасувати.

## Огляд

field-group = Група
no-group = Без групи
apply = Застосувати
field-cpus = Процесори
field-memory-size = Памʼять
field-disk-size = Диск
disk-usage = { $size } (зайнято { $used })
field-iso = Образ ISO
field-image = Образ
no-iso = Не вибрано
field-machine-type = Тип машини
field-firmware = Прошивка
field-board = Плата
boot-from-card = Ядро з SD-карти
field-arch = Архітектура
platform-x86-32 = x86 (32-біт)
field-os = Операційна система
field-hardware = Обладнання
load-cpu = Процесор
load-memory = Памʼять
load-disk = Диск
disk-rates = читання{"\u00A0"}{ $read }, запис{"\u00A0"}{ $write }
disk-read = читання{"\u00A0"}{ $read }
disk-write = запис{"\u00A0"}{ $write }
percent = { $value }%
memory-of = { $used } з { $total }

## Екран

machine-stopped = Машину вимкнено
machine-saved = Стан машини збережено
waiting-screen = Очікування екрана...
menu-machine = Машина
menu-view = Вигляд
menu-input = Введення
menu-devices = Пристрої
menu-fullscreen = На весь екран
menu-fit-guest = Підгонка розміру екрана
menu-attach = Повернути в головне вікно
menu-reset = Скинути
menu-cable = Кабель мережі
menu-cable-n = Кабель мережі { $number }
menu-no-drives = Немає приводів
screen-detached = Екран в окремому вікні
attach = Повернути
detach = Відкріпити
ctrl-alt-del = Ctrl+Alt+Del
screen-hint-click = Клацніть по екрану, щоб керувати машиною
screen-hint-captured = Клавіатура в машині. Правий Ctrl - повернути.

## Журнал

refresh = Оновити
log-empty = Записів немає

## Нова машина

create-title = Нова віртуальна машина
field-name = Назва
choose-iso = Вибрати...
choose-iso-title = Виберіть образ ISO
choose-system-image-title = Виберіть образ ISO або образ системи (.img, .img.xz)
board-needs-image = Платі потрібен образ її системи, .img або .img.xz: наприклад, Raspberry Pi OS.
iso-choose = Вибрати образ
iso-eject = Вийняти диск
drive-disk = Диск
drive-cd = Привід CD/DVD
drive-drivers = Диск драйверів
light-network = Мережа
light-network-unplugged = Мережа: відʼєднано
field-network = Мережа
field-network-mode = Режим
network-nat = NAT
network-internal = Внутрішня мережа
network-tunnel = UDP-тунель
network-none = Не підключено
field-nat-net = Мережа NAT
field-forwards = Переспрямування портів
forward-add = Додати
forward-remove = Видалити правило
forward-host-port = хост
forward-guest-port = гість
field-internal = Назва мережі
field-tunnel-port = Локальний порт
field-tunnel-remote = Віддалений кінець
field-mac = MAC-адреса
field-link = Кабель підключено
field-capture = Записувати трафік
field-capture-file = Запис трафіку
network-unplugged = кабель відʼєднано
network-summary-nat = NAT, { $net }
network-bridge = Мережевий міст
network-summary-bridge = Міст { $name }
field-bridge = Міст
bridge-wifi-hint = Лише дротова мережа: через Wi-Fi міст не працює
bridge-help = Як створити міст
bridge-none = На цьому компʼютері немає мосту, до якого QEMU може підключити машину
bridge-helper-missing = Не встановлено qemu-bridge-helper з QEMU: міст недоступний
bridge-helper-not-root = qemu-bridge-helper працює не від root: міст недоступний
bridge-gone = Мосту { $name } на цьому компʼютері немає
bridge-not-allowed = Міст { $name } не дозволений у /etc/qemu/bridge.conf
bridge-wireless = У мосту є порт Wi-Fi: через нього машина, найпевніше, не вийде в мережу
network-summary-internal = Внутрішня мережа { $name }
network-summary-tunnel = UDP-тунель, порт { $port } -> { $remote }
settings-network-bad = Перевірте мережу: адресу NAT, порти, назву мережі, тунель або MAC-адресу.
field-clock = Годинник гостя
clock-utc = UTC
clock-localtime = Місцевий час
field-hyperv = Hyper-V для Windows
section-hardware = Обладнання
group-boot = Завантаження
group-boot-order = Порядок завантаження
boot-up = Вище
boot-down = Нижче
settings-boot-bad = Виберіть хоча б один пристрій, з якого машина завантажується.
group-clock = Годинник
field-sync-time = Звіряти час після відновлення
group-agent = Гостьовий агент
field-agent-state = Стан
field-agent-shutdown = Вимикати через агента
agent-off = машина не працює
agent-answers = відповідає, { $host }
agent-silent = не відповідає
agent-unknown = ще не опитано
settings-devices-hint = Пристрої машини - на вкладці "Обладнання".
device-add = Додати пристрій
device-remove = Видалити
device-memory = Памʼять
device-cpus = Процесори
device-disk = Диск
device-cd = Привід CD/DVD
device-disk-n = Диск { $number }
device-cd-n = CD/DVD { $number }
device-new-disk = Жорсткий диск
device-new-disk-hint = новий порожній, qcow2
device-image = Наявний образ диска
device-image-hint = qcow2, raw, VDI, VMDK або VHDX
device-cd-hint = порожній або з образом ISO
choose-image-title = Виберіть образ диска
field-disk-file = Файл
disk-file-new = Новий файл у теці машини
field-disk-format = Формат
format-unknown = Визначиться під час застосування
field-read-only = Лише читання
read-only-mark = лише читання
no-disk = Немає
settings-storage-bad = Перевірте диски й приводи: шину, лише читання або кількість пристроїв на контролері.
device-network = Мережева карта
device-network-n = Мережева карта { $number }
field-network-n = Мережа { $number }
device-video = Відеокарта
device-usb = USB
device-network-hint = NAT, міст, внутрішня мережа, тунель
device-tpm-hint = потрібен Windows 11
device-folder = Спільна папка
device-folder-n = Спільна папка { $number }
device-folder-hint = папка цього компʼютера в гості
choose-folder-title = Виберіть папку, спільну з гостем
settings-folder-bad = Назва спільної папки: літери, цифри, "-", "_" і ".", перша - літера або цифра, до 36 байтів (18 літер кирилицею), у кожної папки своя.
group-folder = Папка
field-folder-path = Шлях
field-folder-name = Назва в гості
field-folder-state = Стан
# The states as words on the folder's page; the short ones stand after its name in the lists.
folder-new = Зʼявиться в гості після застосування і запуску
folder-ready = Готова до запуску машини
folder-shared = Доступна гостю
folder-missing = недоступна
folder-missing-why = Папки немає на цьому компʼютері або її не можна прочитати: машина не запуститься. Поверніть папку або видаліть її з машини.
folder-lost = втрачена
folder-lost-why = Програма, що обслуговувала папку, завершилася: програми гостя, які звертаються до папки, зависають. Вимкніть машину і запустіть її знову.
folder-lost-title = Спільну папку втрачено
folder-lost-body = Машина { $name } втратила { $count ->
    [one] спільну папку { $folders }
   *[other] спільні папки: { $folders }
}. Програми гостя, які звертаються { $count ->
    [one] до неї
   *[other] до них
}, зависають. Вимкніть машину і запустіть її знову; якщо вона не вимикається, натисніть "Вимкнути живлення".
group-folder-guest = Підключення в гості Linux
folder-command = Команда
folder-fstab = Рядок для /etc/fstab
folder-writers = Писати в папку можуть root і користувач із uid 1000, зазвичай перший у системі. Решта користувачів гостя лише читає те, що відкрито для всіх.
folder-readers = Папку читають root і користувач із uid 1000, зазвичай перший у системі. Решта користувачів гостя читає лише те, що відкрито для всіх.
group-folder-windows = Диск у гості Windows
folder-windows-asking = Запитуємо Windows...
folder-windows-off = Щоб підключити папку як диск, запустіть машину.
folder-windows-silent = Гостьовий агент не відповідає: Windows ще запускається або не має гостьових інструментів. Вони є на диску драйверів.
folder-windows-no-tools = У Windows немає гостьових інструментів зі спільними папками. Встановіть їх із диска драйверів.
folder-windows-connecting = Папки підключаються. Перший раз це триває кілька хвилин.
folder-windows-none = Не підключена
folder-windows-drive = Підключена як диск { $drive }
folders-connect = Підключити у Windows
folders-connect-hint = Підключає всі спільні папки машини. Після зміни папок натисніть ще раз.
winfsp-installs = Перший раз у Windows встановлюється WinFsp, ліцензія { $license }.
copy = Копіювати
group-medium = Носій
group-connection = Підключення
group-adapter = Адаптер
field-disk-used = Зайнято на хості
field-tpm-kind = Емуляція
device-tpm-detail = swtpm; ключі зберігаються разом із машиною
forward-list = Правила
outdated-title = QVirt оновлено
outdated-window = Це вікно - попередньої версії і не розуміє нову службу QVirt. Перезапустіть його; машини працюватимуть далі.
outdated-daemon = Служба QVirt - попередньої версії. Її буде перезапущено разом із вікном; машини працюватимуть далі.
restart = Перезапустити
close = Закрити
restart-failed = Не вдалося перезапустити вікно: { $error }
field-disk = Диск, ГБ
field-memory = Памʼять, МБ
create = Створити
cancel = Скасувати
field-disk-bus = Шина диска
field-nic = Мережева карта
field-video = Відеокарта
video-fit-hint = Підгонка розміру екрана під вікно - лише з VirtIO
field-usb = USB
field-addresses = IP-адреси
field-drivers = Диск драйверів virtio-win
field-drivers-image = Диск драйверів
drivers-absent = Не завантажено
drivers-downloading = Завантажується: { $done } з { $total }
drivers-downloading-unknown = Завантажується: { $done }
drivers-failed = Не вдалося завантажити
expert-mode = Експертний режим
basic-mode = Базовий режим
os-other-linux = Інший Linux
os-other = Інша ОС
os-32-bit = { $name } (32-біт)
os-arm64 = { $name } (ARM 64)
template-summary = { $memory } памʼяті, { $cpus ->
    [one] { $cpus } процесор
    [few] { $cpus } процесори
   *[many] { $cpus } процесорів
}, диск { $disk }
conflict-uefi-ide = UEFI не працює з диском IDE: такий диск дає старий чипсет i440FX, який тут завантажується лише з BIOS.
conflict-board = Плата має власне обладнання: SD-карту, екран, USB і USB Ethernet. Змінюється лише годинник, а SD-карта буває тільки в плати.
conflict-arm = Машина ARM завантажується лише з UEFI без Secure Boot і має диски й відеокарту VirtIO, USB 3, без TPM і Hyper-V.

## Помилки

error-title = Щось пішло не так
ok = Гаразд

# Sizes, as the WMDE stack prints them: powers of 1024, labelled as Windows labels them.
# The space is a no-break one: a line breaks before a number, never before its unit.
size-b = { $value }{"\u00A0"}Б
size-kb = { $value }{"\u00A0"}КБ
size-mb = { $value }{"\u00A0"}МБ
size-gb = { $value }{"\u00A0"}ГБ
size-tb = { $value }{"\u00A0"}ТБ
size-rate = { $size }/с

# Import of a VirtualBox machine or an appliance.
import = Імпорт
import-title = Імпорт машини
choose-import-title = Виберіть машину для імпорту: VirtualBox (.vbox), OVA або OVF
import-filter = Машини VirtualBox, OVA і OVF
import-hardware = Обладнання
import-link = Підключити диски як є
import-link-hint = Без копії: VirtualBox і QVirt ділитимуть диски, тож ніколи не запускайте машину в обох. Інакше диски копіюються, а машина VirtualBox лишається як була.
import-copy-total = Копії дисків займуть близько { $size }.
import-disk-copy = { $file }, { $format }, { $bus }, { $size }; копія займе близько { $used }
import-disk-link = { $file }, { $format }, { $bus }, { $size }; підключається як є
import-notes = Що не переноситься
import-preparing = Підготовка імпорту...
import-copying = Копіювання дисків: { $percent }% ({ $done } з { $total })
import-checking = Перевірка і копіювання дисків: { $percent }% ({ $done } з { $total })
import-confirm = Імпортувати
import-mode-bridged = мережевому мості
import-mode-host-only = мережі лише з хостом
import-mode-nat-network = мережі NAT
import-note-saved-state = Машина має збережений стан, він не переноситься: машина приїде вимкненою, наче їй вимкнули живлення. Якщо можете, спершу вимкніть систему у VirtualBox.
import-note-snapshots = Знімки не переносяться, лише поточний стан машини.
import-note-uefi-variables = Змінні UEFI не переносяться: записи завантаження і стан Secure Boot. Прошивка завантажить типовий завантажувач диска.
import-note-tpm-state = TPM приїде порожнім: його ключі лишаються у VirtualBox. BitLocker попросить ключ відновлення.
import-note-tpm-12 = У QVirt немає TPM 1.2: машина приїде без TPM.
import-note-controller = У QVirt немає контролера { $controller }: його диски підуть на SATA, і Windows може з них не завантажитися.
import-note-ide-to-sata = Диск IDE машини з UEFI піде на SATA.
import-note-network-mode = Мережева карта { $card } підключена до { $mode }, якої в QVirt немає: вона приїде на NAT.
import-note-bridge = Мережева карта { $card } у мості з пристроєм { $device }, але тут немає мосту з ним, до якого QEMU може підключитися: вона приїде на NAT.
import-note-bridge-off = Мережева карта { $card } у VirtualBox у мості з пристроєм { $device }: вона приїде на NAT, як просили при імпорті.
import-note-not-attached = Мережева карта { $card } ні до чого не підключена: вона приїде на NAT з витягнутим кабелем.
import-note-nic-model = Мережева карта { $card } - { $model }, якої в QVirt немає: вона приїде як Intel e1000.
import-note-cd-empty = Образу { $image } немає: привід приїде порожнім.
import-note-floppy = Дисководи не переносяться.
import-note-shared-folders = Спільні папки ({ $count }) не переносяться.
import-note-folder-missing = Спільної папки { $path } немає на цьому компʼютері або її не можна прочитати: вона не переноситься.
import-note-folder-read-only = Спільна папка { $path } приїде лише для читання: з правом запису гість міг би підмінити { $used }.
import-note-folder-replaceable = Спільна папка { $path } не переноситься: вона лежить у папці, у яку пише гість машини { $machine }, і він міг би її підмінити.
import-note-folders-mount = Спільні папки в гості треба підключити заново: як саме, сказано на сторінці папки в "Обладнанні", а для Windows там є кнопка.
import-note-3d = 3D-прискорення не переноситься: екран буде VGA.
import-note-too-many = Більше, ніж має машина QVirt ({ $what }): решта лишиться.
import-note-nested-group = Група { $group } вкладена: машина потрапить до першої групи шляху.
import-note-network-named = Мережева карта { $card } підключена до мережі { $network }, якої в QVirt немає: вона приїде на NAT.
import-note-signature = Підпис OVA не перевіряється, лише контрольні суми її файлів.

## Знімки

# A date with its time in lists: the parts have their leading zeros.
date-time = { $day }.{ $month }.{ $year } { $time }
snapshot-name = Знімок { $number }
snapshot-memory = { $date }, з памʼяттю { $size }
snapshot-off = { $date }, машина вимкнена
snapshot-current = Поточний стан іде від цього знімка
section-snapshots = Знімки
snapshots-empty = Знімків ще немає
snapshot-take = Створити знімок
snapshot-restore = Повернутися
snapshot-no-board = Для плат знімків немає: SD-карта - образ raw, а знімки бувають лише в qcow2.
snapshot-no-disk = Знімок не зробити: диск { $number }, { $file }, має формат { $format }, а знімки бувають лише в qcow2.
snapshot-unfinished = Повернення до знімка "{ $name }" не завершено: машина не запуститься, доки ви не повернетеся до нього ще раз або до іншого знімка.
snapshot-take-title = Новий знімок
snapshot-take-body = Машина зупиниться, доки записується її памʼять, і сама піде далі.
snapshot-name-taken = Знімок із такою назвою вже є.
snapshot-name-long = Назва довша за { $max } символи.
snapshot-restore-title = Повернутися до знімка "{ $name }"?
snapshot-restore-body = Диски, налаштування і памʼять машини стануть такими, як у знімку. USB-пристрої хоста лишаться ті, що підключені зараз.
snapshot-restore-lost = Поточний стан буде втрачено.
snapshot-restore-starts = Машина перезапуститься і піде далі зі знімка.
snapshot-restore-off = Машину буде вимкнено: у цьому знімку немає памʼяті.
snapshot-restore-first = Спершу зробити знімок поточного стану
snapshot-delete-title = Видалити знімок "{ $name }"?
snapshot-delete-body = Поточний стан машини та інші знімки лишаться. Цю дію не можна скасувати.
snapshot-taking = Створюється знімок...
snapshot-taking-running = Створюється знімок. Машина стоїть, доки записується її памʼять...
snapshot-restoring = Повернення до знімка...
snapshot-deleting = Знімок видаляється...

# USB devices of the host given to a machine.
usb-none = Немає пристроїв
usb-unnamed = Пристрій { $id }
usb-name-port = { $name } ({ $port })
usb-name-busy = { $name } (зайнято)
usb-give = Підключити до машини
usb-connect = Підключити
usb-input-menu = Хост лишиться без нього
usb-place = Порт { $port }, { $id }
usb-connected = Підключено до машини
usb-connecting = Підключається, може знадобитися пароль
usb-ready = Підключиться під час запуску машини
usb-absent = Не вставлено: підключиться, щойно буде вставлено
usb-failed = Не підключено: { $reason }
usb-other-machine = Підключено до машини "{ $name }"
usb-held = Зайнято іншою програмою
usb-input = Пристрій введення: хост лишиться без нього, доки він у машині
usb-mounted = Змонтовано в { $path }: буде відмонтовано, якщо змонтовано для вас
usb-full = Місць більше немає: щоб додати пристрій, приберіть інший
group-usb-given = Пристрої хоста в машині
group-usb-offered = Вставлені в хост
usb-given-none = Машина не має пристроїв хоста
usb-given-hint = Машина отримує ці пристрої щоразу, коли їх вставлено.
