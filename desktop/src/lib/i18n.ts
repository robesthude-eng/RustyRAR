// Small built-in translations for the Windows/Tauri GUI.
// The English text is the lookup key. If a language has no entry for a key,
// `t` returns the English text, so new languages can be added step by step.

export type Language = "en" | "ru";

export const LANGUAGE_STORAGE_KEY = "rustyrar.language";

const ru: Record<string, string> = {
  "About RustyRAR": "О RustyRAR",
  "Add at least one file or folder to compress.": "Добавьте хотя бы один файл или папку для сжатия.",
  "All entries": "Все записи",
  "Archive": "Архив",
  "Archive format": "Формат архива",
  "Archives": "Архивы",
  "Back": "Назад",
  "Check now": "Проверить сейчас",
  "Choose an output archive path.": "Выберите путь к выходному архиву.",
  "Clear filter": "Сбросить фильтр",
  "Clear the filter or change archive scope in the sidebar.": "Сбросьте фильтр или измените область архива в боковой панели.",
  "Close": "Закрыть",
  "Close dialog": "Закрыть окно",
  "Close preview": "Закрыть просмотр",
  "Collapse sidebar": "Свернуть боковую панель",
  "Color theme": "Цветовая тема",
  "Compress with RustyRAR": "Сжать с помощью RustyRAR",
  "Compression level": "Уровень сжатия",
  "Copy archive path": "Копировать путь к архиву",
  "Copy path": "Копировать путь",
  "Create archive": "Создать архив",
  "Current location": "Текущее расположение",
  "Destination archive": "Целевой архив",
  "Destination folder": "Папка назначения",
  "Dismiss notification": "Скрыть уведомление",
  "Drag files here to compress or extract": "Перетащите файлы сюда для сжатия или распаковки",
  "Drop files to compress, or drop an archive to open": "Перетащите файлы для сжатия или архив для открытия",
  "Drop to open archive or compress files": "Перетащите, чтобы открыть архив или сжать файлы",
  "Elapsed time": "Прошло времени",
  "Enable Windows Explorer context menu": "Включить меню Проводника Windows",
  "Encrypt archive entries": "Шифровать записи архива",
  "Encrypted": "Зашифровано",
  "Encrypted entry": "Зашифрованная запись",
  "Encryption password": "Пароль шифрования",
  "Enter strong password": "Введите надёжный пароль",
  "Expand sidebar": "Развернуть боковую панель",
  "Explorer items": "Элементы проводника",
  "Extract Here": "Распаковать здесь",
  "Extract archive": "Распаковать архив",
  "Extract files": "Распаковать файлы",
  "Extract files to": "Распаковать файлы в",
  "Extract here": "Распаковать здесь",
  "Extract to archive folder": "В папку с архивом",
  "Extract to custom path": "В указанную папку",
  "Extract to folder": "Распаковать в папку",
  "Extraction mode": "Режим распаковки",
  "Fast": "Быстро",
  "File": "Файл",
  "Files only": "Только файлы",
  "Filter entries": "Фильтр записей",
  "Folder": "Папка",
  "Folder inside archive. Double-click to open or extract this folder directly.": "Папка внутри архива. Дважды щёлкните, чтобы открыть или распаковать её.",
  "Folder is empty": "Папка пуста",
  "Folders only": "Только папки",
  "Forward": "Вперёд",
  "Incorrect password.": "Неверный пароль.",
  "Incorrect password. Try again.": "Неверный пароль. Попробуйте ещё раз.",
  "Leave blank if unencrypted": "Оставьте пустым, если архив не зашифрован",
  "List density": "Плотность списка",
  "Maximize": "Развернуть",
  "Maximum": "Максимальное",
  "Method": "Метод",
  "Minimize": "Свернуть",
  "Modified": "Изменён",
  "Name": "Имя",
  "No archive open": "Архив не открыт",
  "No file selected": "Файл не выбран",
  "No files match the current filter in this directory.": "В этой папке нет файлов, подходящих под фильтр.",
  "No matching entries": "Нет подходящих записей",
  "Normal": "Обычное",
  "Open archive": "Открыть архив",
  "Open folder": "Открыть папку",
  "Open or drop an archive": "Откройте или перетащите архив",
  "Operation cancelled": "Операция отменена",
  "Operation failed": "Операция не выполнена",
  "Overwrite existing files": "Перезаписывать существующие файлы",
  "Packed": "Упаковано",
  "Password": "Пароль",
  "Password required": "Требуется пароль",
  "Pause": "Пауза",
  "Paused": "Приостановлено",
  "Preview": "Просмотр",
  "Preview pane": "Панель просмотра",
  "Quick access": "Быстрый доступ",
  "Ratio": "Степень сжатия",
  "Ready": "Готово",
  "Resume": "Продолжить",
  "Run in background": "Выполнять в фоне",
  "Select": "Выбрать",
  "Select any text, code, or image entry to inspect its contents without extracting.": "Выберите текстовый, программный или графический файл, чтобы посмотреть его содержимое без распаковки.",
  "Select extraction folder": "Выберите папку для распаковки",
  "Select files to compress": "Выберите файлы для сжатия",
  "Select folders to compress": "Выберите папки для сжатия",
  "Send to background": "В фон",
  "Settings": "Настройки",
  "Show progress window": "Показать окно прогресса",
  "Sidebar navigation": "Навигация боковой панели",
  "Size": "Размер",
  "Speed": "Скорость",
  "This folder inside the archive contains no files.": "Эта папка в архиве не содержит файлов.",
  "Time left": "Осталось",
  "Type": "Тип",
  "Unlock archive": "Разблокировать архив",
  "Update now": "Обновить сейчас",
  "Updates": "Обновления",
  "Windows Explorer context menu": "Контекстное меню Проводника Windows",
  "Worker threads": "Потоки обработки",
  "Language": "Язык",
  "RAR level (0-5)": "Уровень RAR (0–5)",
  "Recovery record %": "Recovery record, %",
  "Volume size MB": "Размер тома, МБ",
  "Empty = one file": "Пусто = один файл",
  "Solid archive": "Solid-архив",
  "Encrypt file names too": "Шифровать и имена файлов",
  "Encrypt file names too (needs password)": "Шифровать и имена файлов (нужен пароль)",
  "Available for ZIP, 7Z and RAR": "Доступно для ZIP, 7Z и RAR",
  "Encrypting file names needs a password.": "Для шифрования имён файлов нужен пароль.",
  "Volume size must be a whole number of MB.": "Размер тома — целое число МБ.",
};

const dictionaries: Record<Language, Record<string, string>> = {
  en: {},
  ru,
};

function detectLanguage(): Language {
  const saved = typeof localStorage !== "undefined" ? localStorage.getItem(LANGUAGE_STORAGE_KEY) : null;
  if (saved === "en" || saved === "ru") return saved;
  const nav = typeof navigator !== "undefined" ? navigator.language : "en";
  return nav.toLowerCase().startsWith("ru") ? "ru" : "en";
}

let currentLanguage: Language = detectLanguage();

export function getLanguage(): Language {
  return currentLanguage;
}

export function setLanguage(lang: Language): void {
  localStorage.setItem(LANGUAGE_STORAGE_KEY, lang);
  currentLanguage = lang;
}

/** Translate a English UI string. Falls back to the English text. */
export function t(text: string): string {
  return dictionaries[currentLanguage][text] ?? text;
}
