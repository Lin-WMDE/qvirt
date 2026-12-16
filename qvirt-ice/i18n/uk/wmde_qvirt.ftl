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
settings-hint-running = Машина працює: змінюються лише назва, значок, образ ISO, переспрямування портів, кабель і запис трафіку. Щоб змінити решту, вимкніть машину.
settings-hint-saved = Стан машини збережено: змінюються лише назва, значок, переспрямування портів, кабель і запис трафіку. Щоб змінити решту, запустіть машину або скиньте збережений стан.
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
no-iso = Не вибрано
field-machine-type = Тип машини
field-firmware = Прошивка
field-os = Операційна система
field-hardware = Обладнання
load-cpu = Процесор
load-memory = Памʼять
load-disk = Диск
disk-rates = читання { $read }, запис { $write }
percent = { $value } %
memory-of = { $used } з { $total }

## Екран

machine-stopped = Машину вимкнено
machine-saved = Стан машини збережено
waiting-screen = Очікування екрана...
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
iso-choose = Вибрати образ
iso-eject = Вийняти диск
drive-disk = Диск
drive-cd = Привід CD/DVD
drive-drivers = Диск драйверів
field-network = Мережа
field-network-mode = Підключення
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
network-summary-internal = Внутрішня мережа { $name }
network-summary-tunnel = UDP-тунель, порт { $port } -> { $remote }
settings-network-bad = Перевірте мережу: адресу NAT, порти, назву мережі, тунель або MAC-адресу.
field-disk = Диск, ГБ
field-memory = Памʼять, МБ
create = Створити
cancel = Скасувати
field-disk-bus = Шина диска
field-nic = Мережева карта
field-video = Відеокарта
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
template-summary = { $memory } памʼяті, { $cpus ->
    [one] { $cpus } процесор
    [few] { $cpus } процесори
   *[many] { $cpus } процесорів
}, диск { $disk }
conflict-uefi-ide = UEFI не працює з диском IDE: такий диск дає старий чипсет i440FX, який тут завантажується лише з BIOS.

## Помилки

error-title = Щось пішло не так
ok = Гаразд
