const TEXTS = {
  fa: {
    name: 'حرف‌نویس', speak: 'گفتن', archive: 'آرشیو', settings: 'تنظیمات', other: 'English',
    start: 'شروع صحبت', stop: 'پایان صحبت', listening: 'در حال شنیدن…', finishing: 'در حال نهایی کردن متن…',
    speak_hint: 'دکمهٔ میکروفون را بزنید و صحبت کنید. متن هم‌زمان همین‌جا نوشته می‌شود و صدایتان از این دستگاه بیرون نمی‌رود.',
    speak_hint_remote: 'دکمهٔ میکروفون را بزنید و صحبت کنید. متن هم‌زمان همین‌جا نوشته می‌شود.',
    speak_edit: 'هر جا اشتباه نوشته شد، روی متن کلیک کنید و اصلاحش کنید.',
    auto: 'تشخیص خودکار', language: 'زبان گفتار', copy: 'کپی', copied: 'متن کپی شد.', clear: 'پاک کردن', open_item: 'باز کردن در آرشیو',
    files: 'تبدیل فایل صوتی یا ویدیو', files_hint: 'یا فایل‌ها را هر جای صفحه رها کنید.', drop: 'فایل‌ها را رها کنید', uploading: 'در حال فرستادن فایل…',
    unsupported: n => `این نوع فایل پشتیبانی نمی‌شود: ${n}`,
    mic_denied: 'اجازهٔ میکروفون داده نشده است. از تنظیمات مرورگر اجازه بدهید و دوباره بزنید.',
    mic_missing: 'میکروفونی پیدا نشد.', mic_https: 'مرورگر فقط در نشانی https یا روی همین دستگاه اجازهٔ میکروفون می‌دهد.',
    lost: 'ارتباط با برنامه قطع شد.', search: 'جستجو در همهٔ متن‌ها', no_hits: 'چیزی پیدا نشد.', empty: 'هنوز متنی ندارید. صحبت کنید یا فایلی را رها کنید.',
    more: 'بیشتر', queued: 'در صف', working: 'در حال تبدیل', importing: 'در حال آماده‌سازی', error: 'ناموفق', retry: 'تبدیل دوباره',
    file: 'فایل', live: 'میکروفون', dictation: 'تایپ صوتی', watch: 'پوشه', meeting: 'جلسه',
    back: 'آرشیو', rename: 'تغییر نام', remove: 'حذف', remove_ask: 'این متن و صدای آن حذف شود؟', edit: 'اصلاح متن', save: 'ذخیره', cancel: 'انصراف',
    download: 'دانلود', no_speech: 'گفتاری در این صدا پیدا نشد.', not_found: 'این متن دیگر وجود ندارد.',
    s_lang: 'زبان', s_lang_hint: 'اگر همیشه به یک زبان صحبت می‌کنید، همان را انتخاب کنید تا متن سریع‌تر شروع شود.',
    s_vocab: 'واژه‌نامهٔ شخصی', s_vocab_hint: 'اسم‌ها و اصطلاحاتی که باید درست نوشته شوند، هر کدام در یک خط.',
    s_keep: 'صداها را هم نگه دار', s_keep_hint: 'برای گوش دادن دوباره. اگر خاموش باشد فقط متن می‌ماند.',
    s_models: 'زبان‌های نصب‌شده', s_add: 'افزودن زبان', install: 'نصب', installing: 'در حال دانلود', installed: 'زبان نصب شد.',
    s_watch: 'پوشه‌های زیر نظر', s_watch_hint: 'هر صدا یا ویدیویی که در این پوشه‌ها بیاید خودکار تبدیل می‌شود و متنش کنار خودش ذخیره می‌شود.',
    s_watch_path: 'نشانی کامل پوشه', add: 'افزودن',
    s_dict: 'تایپ صوتی در همهٔ برنامه‌ها', s_dict_hint: 'در هر برنامه‌ای کلید را بزنید و صحبت کنید؛ متن همان‌جا که مکان‌نماست نوشته می‌شود.',
    s_hotkey: 'کلید میانبر', s_hotkey_hint: 'روی کادر کلیک کنید و کلیدها یا دکمهٔ ماوس را بزنید. دکمهٔ ماوسی که انتخاب شود کار دیگری انجام نمی‌دهد.',
    s_hotkey_new: 'میانبر تازه', s_hotkey_more: 'برای زبان دیگر', s_mode_same: 'زبان تنظیمات',
    s_bar: 'دکمهٔ شناور روی صفحه باشد', s_bar_hint: 'با کلیک، صحبت شروع و متوقف می‌شود و دکمهٔ ارسال، Enter هم می‌زند. با ماوس جابه‌جا می‌شود و راست‌کلیک، زبان و بستن را نشان می‌دهد.', send: 'ارسال (Enter)', close_bar: 'بستن نوار (از آیکن کنار ساعت برمی‌گردد)',
    s_rules: 'وقتی گفتم … بنویس …', s_rules_hint: 'برای کلمه‌هایی که با املای خاص می‌خواهید (داکر ← Docker) یا متن‌های آماده مثل امضا و نشانی.', s_say: 'وقتی گفتم', s_write: 'بنویس',
    s_commands: 'فرمان‌های صوتی', s_commands_hint: '«خط بعد»، «پاراگراف بعد»، «علامت سؤال»، «علامت تعجب»، «علامت ویرگول»، «علامت نقطه». اگر بعد از یک مکث فقط بگویید «پاکش کن»، جملهٔ قبلی پاک می‌شود.',
    s_update: 'نسخهٔ تازه:', updating: 'در حال دانلود نسخهٔ تازه؛ برنامه خودش دوباره باز می‌شود.',
    MouseMiddle: 'دکمهٔ وسط ماوس', MouseBack: 'دکمهٔ کناری ماوس (عقب)', MouseForward: 'دکمهٔ کناری ماوس (جلو)', s_hold: 'فقط تا وقتی کلید را نگه داشته‌ام گوش بده',
    s_paste: 'متن را با چسباندن وارد کن', s_paste_hint: 'برای برنامه‌هایی که حروف تایپ‌شده را جا می‌اندازند.', s_dict_save: 'متن‌های تایپ صوتی را در آرشیو نگه دار',
    s_api: 'اتصال برنامه‌های دیگر', s_api_hint: 'هر برنامه‌ای که با تبدیل گفتار OpenAI کار می‌کند، با این نشانی و هر نام مدلی مثل whisper-1 کار می‌کند.',
    saved: 'ذخیره شد.', setup: 'زبان گفتارتان را انتخاب کنید', setup_hint: 'مدل زبان یک بار دانلود می‌شود (حدود ۳۵ مگابایت) و بعد از آن همه‌چیز بدون اینترنت کار می‌کند.',
    key: 'کلید ورود', login: 'ورود', bad_key: 'کلید درست نیست.', version: 'نسخهٔ',
  },
  en: {
    name: 'Harfnevis', speak: 'Speak', archive: 'Archive', settings: 'Settings', other: 'فارسی',
    start: 'Start speaking', stop: 'Stop', listening: 'Listening…', finishing: 'Finishing the text…',
    speak_hint: 'Press the microphone and speak. The text appears here as you talk, and your voice never leaves this device.',
    speak_hint_remote: 'Press the microphone and speak. The text appears here as you talk.',
    speak_edit: 'Click the text to correct anything written wrong.',
    auto: 'Detect language', language: 'Spoken language', copy: 'Copy', copied: 'Text copied.', clear: 'Clear', open_item: 'Open in archive',
    files: 'Transcribe an audio or video file', files_hint: 'or drop files anywhere on the page.', drop: 'Drop the files', uploading: 'Sending the file…',
    unsupported: n => `This type of file is not supported: ${n}`,
    mic_denied: 'The microphone is blocked. Allow it in the browser settings and press again.',
    mic_missing: 'No microphone was found.', mic_https: 'Browsers allow the microphone only on https addresses or on this device itself.',
    lost: 'The connection to the app was lost.', search: 'Search all transcripts', no_hits: 'Nothing found.', empty: 'No transcripts yet. Speak, or drop a file.',
    more: 'More', queued: 'Waiting', working: 'Transcribing', importing: 'Preparing', error: 'Failed', retry: 'Transcribe again',
    file: 'File', live: 'Microphone', dictation: 'Dictation', watch: 'Folder', meeting: 'Meeting',
    back: 'Archive', rename: 'Rename', remove: 'Delete', remove_ask: 'Delete this transcript and its recording?', edit: 'Correct the text', save: 'Save', cancel: 'Cancel',
    download: 'Download', no_speech: 'No speech was found in this recording.', not_found: 'This transcript no longer exists.',
    s_lang: 'Language', s_lang_hint: 'If you always speak one language, choose it: the text starts sooner.',
    s_vocab: 'Personal vocabulary', s_vocab_hint: 'Names and terms that must be written right, one per line.',
    s_keep: 'Keep recordings', s_keep_hint: 'To listen again. When off, only the text stays.',
    s_models: 'Installed languages', s_add: 'Add a language', install: 'Install', installing: 'Downloading', installed: 'Language installed.',
    s_watch: 'Watched folders', s_watch_hint: 'Audio and video that appears in these folders is transcribed, and the text is saved next to it.',
    s_watch_path: 'Full path of the folder', add: 'Add',
    s_dict: 'Dictate into any program', s_dict_hint: 'Press the shortcut in any program and speak; the text is typed where the cursor is.',
    s_hotkey: 'Shortcut', s_hotkey_hint: 'Click the box, then press the keys or a mouse button. A chosen mouse button does nothing else.',
    s_hotkey_new: 'New shortcut', s_hotkey_more: 'for another language', s_mode_same: 'Language from the settings',
    s_bar: 'Show the floating button', s_bar_hint: 'A click starts and stops dictation; send also presses Enter. Drag it anywhere; right-click for the language and to close it.', send: 'Send (Enter)', close_bar: 'Close the bar (the tray icon brings it back)',
    s_rules: 'When I say … write …', s_rules_hint: 'For words with a spelling of their own, or ready texts such as a signature or an address.', s_say: 'When I say', s_write: 'write',
    s_commands: 'Voice commands', s_commands_hint: '"new line", "new paragraph", "question mark", "exclamation mark". After a pause, "delete that" alone removes the sentence before.',
    s_update: 'New version:', updating: 'Downloading the new version; the app opens again by itself.',
    MouseMiddle: 'Middle mouse button', MouseBack: 'Side mouse button (back)', MouseForward: 'Side mouse button (forward)', s_hold: 'Listen only while I hold the shortcut',
    s_paste: 'Insert the text by pasting', s_paste_hint: 'For programs that drop typed characters.', s_dict_save: 'Keep dictated texts in the archive',
    s_api: 'Connect other programs', s_api_hint: 'Programs that support OpenAI speech to text work with this address and any model name, such as whisper-1.',
    saved: 'Saved.', setup: 'Choose the language you speak', setup_hint: 'Its model is downloaded once (about 35 MB). After that everything works offline.',
    key: 'Access key', login: 'Sign in', bad_key: 'The key is not right.', version: 'Version',
  },
}

export const chosenUi = () => localStorage.getItem('ui')
export let ui = chosenUi() || (navigator.language.startsWith('fa') ? 'fa' : 'en')

/** `remember`: the user chose it, so it stays. */
export function setUi(l, remember = false) {
  ui = l
  if (remember) localStorage.setItem('ui', l)
  document.documentElement.lang = l
  document.documentElement.dir = l === 'fa' ? 'rtl' : 'ltr'
  document.title = t('name')
}

/**
 * Writing direction of a transcript: from its language or, when that is not known, its letters. Not dir="auto",
 * which goes by the first letter: a Persian sentence may start with an English name.
 */
export function dirOf(text, lang = '') {
  if (/^(ar|fa|he|ur)\b/.test(lang) || /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufeff]/.test(text)) return 'rtl'
  return /\p{L}/u.test(text) ? 'ltr' : document.documentElement.dir
}

export const t = (key, ...args) => {
  const s = TEXTS[ui][key] ?? key
  return typeof s === 'function' ? s(...args) : s
}

const locale = () => (ui === 'fa' ? 'fa-IR' : 'en')
export const langName = code => {
  try { return new Intl.DisplayNames([locale()], { type: 'language' }).of(code) } catch { return code }
}
export const date = s => new Intl.DateTimeFormat(locale(), { dateStyle: 'medium', timeStyle: 'short' }).format(s * 1000)
export const number = n => n.toLocaleString(locale())
export const clock = s => {
  const two = n => n.toLocaleString(locale(), { minimumIntegerDigits: 2 })
  s = Math.floor(s)
  const m = Math.floor(s / 60)
  return (m >= 60 ? number(Math.floor(m / 60)) + ':' : '') + two(m % 60) + ':' + two(s % 60)
}
