((service, defaultTimeZone) => {
    // ECMA-402 CanonicalizeLocaleList, SupportedLocales and Initialize*.
    // The records stay realm-local; no Page/DOM state enters ICU services.
    // ECMA-402 9.2.1 CanonicalizeLocaleList uses the abstract operations
    // (the [[InitializedLocale]] slot, IsStructurallyValidLanguageTag,
    // CanonicalizeUnicodeLocaleId), never the author-writable Intl.Locale
    // property: V8's Intl::CanonicalizeLocaleList (src/objects/intl-objects.cc)
    // reads JSLocale directly. A polyfill that replaces Intl.Locale and calls
    // Intl.getCanonicalLocales from it must not be re-entered.
    const IntrinsicLocale = Intl.Locale;
    // The prototype methods below replace QuickJS's locale-less versions;
    // V8 routes them through the same Intl objects (builtins-date.cc,
    // builtins-number.cc, builtins-string.cc -> JSDateTimeFormat,
    // JSNumberFormat, Intl::StringLocaleCompare).
    const dateValue = Date.prototype.getTime;
    const numberValue = Number.prototype.valueOf;
    const bigintValue = typeof BigInt === 'function' ? BigInt.prototype.valueOf : undefined;
    function locales(value) {
        if (value === undefined) return [];
        if (typeof value === 'string' || value instanceof IntrinsicLocale) value = [value];
        const object = Object(value), result = [];
        const length = Math.min(Math.max(Number(object.length) || 0, 0), 9007199254740991);
        for (let i = 0; i < length; ++i) {
            if (!(i in object)) continue;
            const item = object[i];
            if (typeof item !== 'string' && (item === null || typeof item !== 'object')) throw new TypeError('Invalid locale');
            const tag = new IntrinsicLocale(String(item)).toString();
            if (!result.includes(tag)) result.push(tag);
        }
        return result;
    }
    // ECMA-402 CoerceOptionsToObject (legacy constructors).
    function options(value) {
        if (value === undefined) return {};
        if (value === null) throw new TypeError('Invalid Intl options');
        return Object(value);
    }
    // ECMA-402 GetOptionsObject (constructors added since ES2020).
    function optionsObject(value) {
        if (value === undefined) return Object.create(null);
        if (value !== null && (typeof value === 'object' || typeof value === 'function')) return value;
        throw new TypeError('Options must be an object');
    }
    function choice(object, key, choices, fallback) {
        const value = object[key];
        if (value === undefined) return fallback;
        const text = String(value);
        if (!choices.includes(text)) throw new RangeError('Value ' + text + ' out of range for Intl options property ' + key);
        return text;
    }
    function integer(object, key, min, max, fallback) {
        return defaultNumber(object[key], key, min, max, fallback);
    }
    function defaultNumber(raw, key, min, max, fallback) {
        if (raw === undefined) return fallback;
        const value = Number(raw);
        if (!Number.isFinite(value) || value < min || value > max) throw new RangeError(key + ' value is out of range.');
        return Math.floor(value);
    }
    function supported(value, settings) {
        const requested = locales(value), opts = options(settings);
        choice(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit');
        return requested.filter(tag => service('supported', tag));
    }
    function resolve(value, opts) {
        choice(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit');
        return supported(value)[0] || 'en-US';
    }
    // A tag's base name and its Unicode (-u-) keywords.
    function unicodeExtension(tag) {
        const subtags = tag.split('-'), keywords = new Map();
        const at = subtags.indexOf('u');
        if (at < 0) return {base: tag, keywords};
        let end = at + 1, key = null;
        for (; end < subtags.length && subtags[end].length !== 1; ++end) {
            const subtag = subtags[end];
            if (subtag.length === 2) {key = subtag; keywords.set(key, '')}
            else if (key !== null) keywords.set(key, keywords.get(key) ? keywords.get(key) + '-' + subtag : subtag);
        }
        const base = subtags.slice(0, at).concat(subtags.slice(end)).join('-');
        return {base, keywords};
    }
    function withKeywords(base, keywords) {
        let tag = base, extension = '';
        for (const [key, value] of keywords) extension += '-' + key + (value && value !== 'true' ? '-' + value : '');
        return extension ? tag + '-u' + extension : tag;
    }
    const numbers = new WeakMap(), dates = new WeakMap(), plurals = new WeakMap(), segmenters = new WeakMap(), segments = new WeakMap();
    const collators = new WeakMap(), relatives = new WeakMap(), lists = new WeakMap(), displays = new WeakMap();
    function record(map, value) {
        const result = map.get(value);
        if (!result) throw new TypeError('Incompatible Intl receiver');
        return result;
    }
    function digits(opts, defaultMaximum) {
        const minimumIntegerDigits = integer(opts, 'minimumIntegerDigits', 1, 21, 1);
        const minimumFractionDigits = integer(opts, 'minimumFractionDigits', 0, 100, 0);
        const maximumFractionDigits = integer(opts, 'maximumFractionDigits', 0, 100, Math.max(defaultMaximum, minimumFractionDigits));
        if (minimumFractionDigits > maximumFractionDigits) throw new RangeError('Invalid fraction digit range');
        return {minimumIntegerDigits, minimumFractionDigits, maximumFractionDigits};
    }
    // ECMA-402 SetNumberFormatDigitOptions (roundingPriority "auto"), as
    // JSNumberFormat::New builds ICU's number::Precision.
    function numberDigits(opts, defaultMinimum, defaultMaximum, notation) {
        const result = {minimumIntegerDigits: integer(opts, 'minimumIntegerDigits', 1, 21, 1)};
        const mnfd = opts.minimumFractionDigits, mxfd = opts.maximumFractionDigits;
        const mnsd = opts.minimumSignificantDigits, mxsd = opts.maximumSignificantDigits;
        result.roundingPriority = choice(opts, 'roundingPriority', ['auto', 'morePrecision', 'lessPrecision'], 'auto');
        const hasSd = mnsd !== undefined || mxsd !== undefined;
        const hasFd = mnfd !== undefined || mxfd !== undefined;
        const needSd = result.roundingPriority === 'auto' ? hasSd : true;
        const needFd = result.roundingPriority === 'auto' ? !(needSd || (!hasFd && notation === 'compact')) : true;
        if (needSd) {
            if (hasSd) {
                result.minimumSignificantDigits = defaultNumber(mnsd, 'minimumSignificantDigits', 1, 21, 1);
                result.maximumSignificantDigits = defaultNumber(mxsd, 'maximumSignificantDigits', result.minimumSignificantDigits, 21, 21);
            } else {
                result.minimumSignificantDigits = 1;
                result.maximumSignificantDigits = 21;
            }
        }
        if (needFd) {
            if (hasFd) {
                let minimum = defaultNumber(mnfd, 'minimumFractionDigits', 0, 100, undefined);
                let maximum = defaultNumber(mxfd, 'maximumFractionDigits', 0, 100, undefined);
                if (minimum === undefined) minimum = Math.min(defaultMinimum, maximum);
                else if (maximum === undefined) maximum = Math.max(defaultMaximum, minimum);
                else if (minimum > maximum) throw new RangeError('maximumFractionDigits value is out of range.');
                result.minimumFractionDigits = minimum;
                result.maximumFractionDigits = maximum;
            } else {
                result.minimumFractionDigits = defaultMinimum;
                result.maximumFractionDigits = defaultMaximum;
            }
        }
        if (!needSd && !needFd) {
            // Compact notation's default: morePrecision of 0 fraction digits
            // and 2 significant digits.
            result.minimumFractionDigits = 0;
            result.maximumFractionDigits = 0;
            result.minimumSignificantDigits = 1;
            result.maximumSignificantDigits = 2;
            result.roundingPriority = 'morePrecision';
            result.compactDefault = true;
        } else if (result.roundingPriority === 'auto' && needSd) {
            result.significant = true;
        } else if (result.roundingPriority !== 'auto') {
            // morePrecision/lessPrecision compare both roundings; this
            // implementation applies the significant-digit one.
            result.significant = true;
        }
        return result;
    }
    function NumberFormat(value, settings) {
        if (!new.target) return new NumberFormat(value, settings);
        const opts = options(settings), locale = resolve(value, opts);
        const style = choice(opts, 'style', ['decimal', 'percent', 'currency', 'unit'], 'decimal');
        // V8 96550751177d src/objects/js-number-format.cc:1157-1222,1270-1292.
        // Validate the three ASCII letters before uppercasing. Read each
        // option once, even if its getter runs author code.
        const code = opts.currency;
        let currency;
        if (code !== undefined) {
            const text = `${code}`;
            if (!/^[A-Za-z]{3}$/.test(text)) throw new RangeError('Invalid currency code: ' + text);
            currency = text.toUpperCase();
        } else if (style === 'currency') {
            throw new TypeError('Currency code is required with currency style.');
        }
        const currencyDisplay = choice(opts, 'currencyDisplay', ['code', 'symbol', 'narrowSymbol', 'name'], 'symbol');
        const currencySign = choice(opts, 'currencySign', ['standard', 'accounting'], 'standard');
        if (style === 'unit') throw new TypeError('Intl number style is not implemented: ' + style);
        const notation = choice(opts, 'notation', ['standard', 'scientific', 'engineering', 'compact'], 'standard');
        if (notation !== 'standard' && notation !== 'compact') throw new TypeError('Intl notation is not implemented: ' + notation);
        // JSNumberFormat::New, js-number-format.cc:1339-1361.
        let minimum = 0, maximum = style === 'percent' ? 0 : 3;
        if (style === 'currency') {
            const digits = service('currency-digits', currency);
            if (digits === undefined) throw new TypeError('Intl number style is not implemented: currency');
            if (notation === 'standard') minimum = maximum = digits;
        }
        const digitOptions = numberDigits(opts, minimum, maximum, notation);
        const compactDisplay = choice(opts, 'compactDisplay', ['short', 'long'], 'short');
        const defaultGrouping = notation === 'compact' ? 'min2' : 'auto';
        // GetBooleanOrStringNumberFormatOption(useGrouping).
        let useGrouping = opts.useGrouping;
        if (useGrouping === undefined) useGrouping = defaultGrouping;
        else if (useGrouping === true) useGrouping = 'always';
        else if (!useGrouping) useGrouping = false;
        else {
            useGrouping = String(useGrouping);
            if (useGrouping === 'true' || useGrouping === 'false') useGrouping = defaultGrouping;
            else if (!['min2', 'auto', 'always'].includes(useGrouping)) throw new RangeError('Value ' + useGrouping + ' out of range for Intl.NumberFormat options property useGrouping');
        }
        const signDisplay = choice(opts, 'signDisplay', ['auto', 'never', 'always', 'exceptZero', 'negative'], 'auto');
        const resolved = {locale, numberingSystem: 'latn', style};
        if (style === 'currency') Object.assign(resolved, {currency, currencyDisplay, currencySign});
        resolved.minimumIntegerDigits = digitOptions.minimumIntegerDigits;
        if (digitOptions.minimumFractionDigits !== undefined) {
            resolved.minimumFractionDigits = digitOptions.minimumFractionDigits;
            resolved.maximumFractionDigits = digitOptions.maximumFractionDigits;
        }
        if (digitOptions.minimumSignificantDigits !== undefined) {
            resolved.minimumSignificantDigits = digitOptions.minimumSignificantDigits;
            resolved.maximumSignificantDigits = digitOptions.maximumSignificantDigits;
        }
        resolved.useGrouping = useGrouping;
        resolved.notation = notation;
        if (notation === 'compact') resolved.compactDisplay = compactDisplay;
        Object.assign(resolved, {signDisplay, roundingIncrement: 1, roundingMode: 'halfExpand', roundingPriority: digitOptions.roundingPriority, trailingZeroDisplay: 'auto'});
        const run = (n, parts) => service('number', locale, n, style, notation, compactDisplay,
            digitOptions.minimumIntegerDigits, digitOptions.minimumFractionDigits || 0, digitOptions.maximumFractionDigits || 0,
            digitOptions.significant ? digitOptions.minimumSignificantDigits : 0, digitOptions.significant ? digitOptions.maximumSignificantDigits : 0,
            +!!digitOptions.compactDefault, useGrouping === false ? 'never' : useGrouping, signDisplay, parts,
            currency, currencyDisplay, currencySign);
        const mathematical = value => typeof value === 'bigint' ? Number(value) : Number(value);
        const special = n => {
            const text = service('special-number', locale, String(n));
            return style === 'percent' ? text + '%' : text;
        };
        const format = value => {
            const n = mathematical(value);
            if (style !== 'currency' && !Number.isFinite(n)) return special(n);
            return run(n, 0);
        };
        const formatToParts = value => {
            const n = mathematical(value);
            if (style === 'currency') return run(n, 1);
            if (Number.isNaN(n)) return [{type:'nan', value:service('special-number', locale, 'NaN')}];
            if (!Number.isFinite(n)) {
                const value = service('special-number', locale, String(n));
                const parts = n < 0
                    ? [{type:'minusSign', value:value.slice(0, -1)}, {type:'infinity', value:value.slice(-1)}]
                    : [{type:'infinity', value}];
                if (style === 'percent') parts.push({type:'percentSign', value:'%'});
                return parts;
            }
            return run(n, 1);
        };
        numbers.set(this, {resolved, format, formatToParts, bound: undefined});
    }
    Object.defineProperty(NumberFormat.prototype, 'format', {get() {
        const r = record(numbers, this);
        if (!r.bound) r.bound = value => r.format(value);
        return r.bound;
    }, configurable: true});
    NumberFormat.prototype.formatToParts = function(value) {return record(numbers, this).formatToParts(value)};
    NumberFormat.prototype.resolvedOptions = function() {return {...record(numbers, this).resolved}};
    NumberFormat.supportedLocalesOf = supported;

    // Time zones (JSDateTimeFormat::New): an explicit timeZone is validated
    // and canonicalised by ICU; otherwise the host default applies.
    const zoneStyles = {short: 1, long: 2, shortOffset: 3, longOffset: 4, shortGeneric: 5, longGeneric: 6};
    const defaultCycles = new Map();
    // The locale's default hour cycle (ICU's DateTimePatternGenerator
    // getDefaultHourCycle), read from how the locale writes midnight.
    function defaultHourCycle(locale) {
        const base = unicodeExtension(locale).base;
        let cycle = defaultCycles.get(base);
        if (cycle === undefined) {
            const parts = service('date', base, 0, 'UTC', '', 0, 1, 0, 0, 0, 0, 0, 1);
            const hour = parts.find(part => part.type === 'hour');
            const midnight = hour ? hour.value.replace(/[^0-9]/g, '') : '00';
            const period = parts.some(part => part.type === 'dayPeriod');
            cycle = midnight === '12' ? 'h12' : midnight === '24' ? 'h24' : period ? 'h11' : 'h23';
            defaultCycles.set(base, cycle);
        }
        return cycle;
    }
    // ECMA-402 CreateDateTimeFormat(locales, options, required, defaults).
    function createDateTimeFormat(value, settings, required, defaults) {
        const opts = options(settings), locale = resolve(value, opts);
        const extension = unicodeExtension(locale);
        const hour12 = opts.hour12 === undefined ? undefined : Boolean(opts.hour12);
        let hourCycle = choice(opts, 'hourCycle', ['h11', 'h12', 'h23', 'h24'], undefined);
        if (hour12 !== undefined) hourCycle = undefined;
        let timeZone = opts.timeZone;
        if (timeZone === undefined) timeZone = defaultTimeZone;
        else {
            const id = service('zone', String(timeZone));
            if (id === undefined) throw new RangeError('Invalid time zone specified: ' + String(timeZone));
            timeZone = id;
        }
        const fields = {};
        for (const [key, allowed] of [
            ['weekday', ['narrow', 'short', 'long']], ['era', ['narrow', 'short', 'long']],
            ['year', ['numeric', '2-digit']], ['month', ['numeric', '2-digit', 'narrow', 'short', 'long']],
            ['day', ['numeric', '2-digit']], ['dayPeriod', ['narrow', 'short', 'long']],
            ['hour', ['numeric', '2-digit']], ['minute', ['numeric', '2-digit']], ['second', ['numeric', '2-digit']]
        ]) fields[key] = choice(opts, key, allowed, undefined);
        fields.fractionalSecondDigits = integer(opts, 'fractionalSecondDigits', 1, 3, undefined);
        fields.timeZoneName = choice(opts, 'timeZoneName', Object.keys(zoneStyles), undefined);
        choice(opts, 'formatMatcher', ['basic', 'best fit'], 'best fit');
        const dateStyle = choice(opts, 'dateStyle', ['full', 'long', 'medium', 'short'], undefined);
        const timeStyle = choice(opts, 'timeStyle', ['full', 'long', 'medium', 'short'], undefined);
        if (dateStyle !== undefined || timeStyle !== undefined) {
            for (const key in fields) if (fields[key] !== undefined) throw new TypeError("Can't set option " + key + ' when ' + (dateStyle !== undefined ? 'dateStyle' : 'timeStyle') + ' is used');
            if (required === 'date' && timeStyle !== undefined) throw new TypeError('Invalid option : timeStyle');
            if (required === 'time' && dateStyle !== undefined) throw new TypeError('Invalid option : dateStyle');
        } else {
            let needDefaults = true;
            if (required === 'date' || required === 'any') {
                for (const key of ['weekday', 'year', 'month', 'day']) if (fields[key] !== undefined) needDefaults = false;
            }
            if (required === 'time' || required === 'any') {
                for (const key of ['dayPeriod', 'hour', 'minute', 'second', 'fractionalSecondDigits']) if (fields[key] !== undefined) needDefaults = false;
            }
            if (needDefaults && (defaults === 'date' || defaults === 'all')) fields.year = fields.month = fields.day = 'numeric';
            if (needDefaults && (defaults === 'time' || defaults === 'all')) fields.hour = fields.minute = fields.second = 'numeric';
        }
        // Map the ECMA-402 fields onto ICU4X's semantic field sets.
        let letters = '', length = 0, precision = 0, yearStyle = 0, zoneStyle = 0;
        if (dateStyle !== undefined) {
            letters = dateStyle === 'full' ? 'ymde' : 'ymd';
            length = dateStyle === 'short' ? 0 : dateStyle === 'medium' ? 1 : 2;
        } else {
            for (const [key, letter] of [['year', 'y'], ['month', 'm'], ['day', 'd'], ['weekday', 'e']]) {
                const selected = fields[key];
                if (selected === undefined) continue;
                letters += letter;
                if (selected === 'short') length = Math.max(length, 1);
                if (selected === 'long') length = 2;
            }
            if (fields.era !== undefined) {
                if (!letters.includes('y')) letters = 'y' + letters;
                yearStyle = 2;
            } else if (fields.year === '2-digit') yearStyle = 1;
            for (const [key, n] of [['hour', 1], ['minute', 2], ['second', 3]]) if (fields[key] !== undefined) precision = n;
            if (fields.fractionalSecondDigits !== undefined) precision = 3 + fields.fractionalSecondDigits;
            if (fields.timeZoneName !== undefined) zoneStyle = zoneStyles[fields.timeZoneName];
        }
        if (timeStyle !== undefined) {
            precision = timeStyle === 'short' ? 2 : 3;
            zoneStyle = timeStyle === 'full' ? 2 : timeStyle === 'long' ? 1 : 0;
            if (dateStyle === undefined) length = timeStyle === 'short' ? 0 : timeStyle === 'medium' ? 1 : 2;
        }
        const resolved = {locale, calendar: 'gregory', numberingSystem: 'latn', timeZone};
        let formatterLocale = extension.base;
        if (precision > 0) {
            const localeDefault = defaultHourCycle(locale);
            let cycle;
            if (hour12 !== undefined) cycle = hour12 ? (localeDefault === 'h11' ? 'h11' : 'h12') : (localeDefault === 'h24' ? 'h24' : 'h23');
            else cycle = hourCycle || (['h11', 'h12', 'h23', 'h24'].includes(extension.keywords.get('hc')) ? extension.keywords.get('hc') : localeDefault);
            // ICU accepts the same Unicode hc locale extension as V8.
            if (cycle !== localeDefault) formatterLocale = extension.base + '-u-hc-' + cycle;
            resolved.hourCycle = cycle;
            resolved.hour12 = cycle === 'h11' || cycle === 'h12';
        }
        if (dateStyle !== undefined || timeStyle !== undefined) {
            if (dateStyle !== undefined) resolved.dateStyle = dateStyle;
            if (timeStyle !== undefined) resolved.timeStyle = timeStyle;
        } else {
            for (const key of ['weekday', 'era', 'year', 'month', 'day', 'dayPeriod', 'hour', 'minute', 'second', 'fractionalSecondDigits', 'timeZoneName']) {
                if (fields[key] !== undefined) resolved[key] = fields[key];
            }
        }
        // V8 js-date-time-format.cc:206-242,334-354,2804ff. The hour
        // width (h/hh, H/HH, ...) is independent of time precision,
        // like MM and dd are independent of the date pattern length.
        const twoDigitMonth = fields.month === '2-digit' ? 1 : 0;
        const twoDigitDay = fields.day === '2-digit' ? 1 : 0;
        const twoDigitHour = fields.hour === '2-digit' ? 1 : 0;
        const run = (value, parts) => {
            let x = value === undefined ? Date.now() : Number(value);
            // TimeClip.
            if (!Number.isFinite(x) || Math.abs(x) > 8.64e15) throw new RangeError('Invalid time value');
            x = Math.trunc(x) + 0;
            return service('date', formatterLocale, x, timeZone, letters, length, precision, yearStyle, zoneStyle,
                twoDigitMonth, twoDigitDay, twoDigitHour, parts);
        };
        return {resolved, format: value => run(value, 0), formatToParts: value => run(value, 1), bound: undefined};
    }
    function DateTimeFormat(value, settings) {
        if (!new.target) return new DateTimeFormat(value, settings);
        dates.set(this, createDateTimeFormat(value, settings, 'any', 'date'));
    }
    Object.defineProperty(DateTimeFormat.prototype, 'format', {get() {
        const r = record(dates, this);
        if (!r.bound) r.bound = value => r.format(value);
        return r.bound;
    }, configurable: true});
    DateTimeFormat.prototype.formatToParts = function(value) {return record(dates, this).formatToParts(value)};
    DateTimeFormat.prototype.resolvedOptions = function() {return {...record(dates, this).resolved}};
    DateTimeFormat.supportedLocalesOf = supported;

    function PluralRules(value, settings) {
        if (!new.target) throw new TypeError('Intl.PluralRules requires new');
        const opts = options(settings), locale = resolve(value, opts);
        const type = choice(opts, 'type', ['cardinal','ordinal'], 'cardinal');
        const resolved = {locale, type, ...digits(opts, 3)};
        resolved.pluralCategories = service('categories', locale, 0, +(type === 'ordinal')).split(',');
        plurals.set(this, resolved);
    }
    PluralRules.prototype.select = function(value) {
        const r = record(plurals, this), n = Number(value);
        // Share decimal digit rounding with NumberFormat before CLDR selection.
        if (!Number.isFinite(n)) return 'other';
        return service('plural', r.locale, n, +(r.type === 'ordinal'), r.minimumFractionDigits, r.maximumFractionDigits);
    };
    PluralRules.prototype.resolvedOptions = function() {const r = record(plurals, this); return {...r, pluralCategories: [...r.pluralCategories]}};
    PluralRules.supportedLocalesOf = supported;

    function segmentData(input, start, end, wordLike) {
        const result = {segment: input.slice(start, end), index: start, input};
        if (wordLike !== undefined) result.isWordLike = wordLike;
        return result;
    }
    class Segments {
        constructor(input, entries, word) {segments.set(this, {input, entries, word})}
        containing(index) {
            const r = record(segments, this);
            let n = Number(index);
            if (Number.isNaN(n)) n = 0;
            else if (Number.isFinite(n)) n = n < 0 ? Math.ceil(n) : Math.floor(n);
            if (n < 0 || n >= r.input.length) return undefined;
            for (let i = r.entries.length - 1; i >= 0; --i) {
                const entry = r.entries[i];
                if (entry.index <= n) {
                    const end = i + 1 < r.entries.length ? r.entries[i + 1].index : r.input.length;
                    return segmentData(r.input, entry.index, end, r.word ? entry.wordLike : undefined);
                }
            }
        }
        [Symbol.iterator]() {
            const r = record(segments, this);
            let i = 0;
            return {
                next() {
                    if (i >= r.entries.length) return {value: undefined, done: true};
                    const entry = r.entries[i];
                    const end = i + 1 < r.entries.length ? r.entries[i + 1].index : r.input.length;
                    ++i;
                    return {value: segmentData(r.input, entry.index, end, r.word ? entry.wordLike : undefined), done: false};
                },
                [Symbol.iterator]() {return this}
            };
        }
    }
    class Segmenter {
        constructor(value, settings) {
            const opts = options(settings), locale = resolve(value, opts);
            const granularity = choice(opts, 'granularity', ['grapheme','word','sentence'], 'grapheme');
            segmenters.set(this, {locale, granularity});
        }
        segment(value) {
            const r = record(segmenters, this), input = String(value);
            const encoded = service('segment', r.locale, input, r.granularity);
            const entries = encoded === '' ? [] : encoded.split(',').map(value => {
                const parts = value.split(':');
                return {index: Number(parts[0]), wordLike: parts[1] === '1'};
            });
            return new Segments(input, entries, r.granularity === 'word');
        }
        resolvedOptions() {return {...record(segmenters, this)}}
        static supportedLocalesOf(value, settings) {return supported(value, settings)}
    }

    // JSCollator::New: usage, numeric/caseFirst (options over -u-kn/-u-kf),
    // sensitivity -> ICU strength, ignorePunctuation -> alternate shifted.
    const sensitivities = {base: 0, accent: 1, variant: 2, case: 3};
    function Collator(value, settings) {
        if (!new.target) return new Collator(value, settings);
        const opts = options(settings);
        const usage = choice(opts, 'usage', ['sort', 'search'], 'sort');
        const locale = resolve(value, opts);
        if (opts.collation !== undefined) String(opts.collation);
        const numericOption = opts.numeric === undefined ? undefined : Boolean(opts.numeric);
        const caseFirstOption = choice(opts, 'caseFirst', ['upper', 'lower', 'false'], undefined);
        const extension = unicodeExtension(locale);
        const keywords = new Map();
        let numeric = numericOption;
        if (numeric === undefined) {
            numeric = extension.keywords.has('kn') && ['', 'true'].includes(extension.keywords.get('kn'));
            if (extension.keywords.has('kn')) keywords.set('kn', numeric ? '' : 'false');
        }
        let caseFirst = caseFirstOption;
        if (caseFirst === undefined) {
            const kf = extension.keywords.get('kf');
            caseFirst = ['upper', 'lower', 'false'].includes(kf) ? kf : 'false';
            if (kf !== undefined) keywords.set('kf', caseFirst);
        }
        const sensitivity = choice(opts, 'sensitivity', Object.keys(sensitivities), 'variant');
        const language = extension.base.split('-')[0];
        const ignorePunctuation = opts.ignorePunctuation === undefined ? language === 'th' : Boolean(opts.ignorePunctuation);
        const icu = new Map();
        if (numeric) icu.set('kn', '');
        if (caseFirst !== 'false') icu.set('kf', caseFirst);
        const icuLocale = withKeywords(extension.base, icu);
        const resolved = {locale: withKeywords(extension.base, keywords), usage, sensitivity, ignorePunctuation, collation: 'default', numeric, caseFirst};
        const compare = (x, y) => service('collate', icuLocale, String(x), String(y), sensitivities[sensitivity], +ignorePunctuation);
        collators.set(this, {resolved, compare, bound: undefined});
    }
    Object.defineProperty(Collator.prototype, 'compare', {get() {
        const r = record(collators, this);
        if (!r.bound) r.bound = (x, y) => r.compare(x, y);
        return r.bound;
    }, configurable: true});
    Collator.prototype.resolvedOptions = function() {return {...record(collators, this).resolved}};
    Collator.supportedLocalesOf = supported;

    // JSRelativeTimeFormat: ICU RelativeDateTimeFormatter per unit/style.
    const relativeUnits = ['second', 'minute', 'hour', 'day', 'week', 'month', 'quarter', 'year'];
    function singularUnit(unit) {
        const text = String(unit);
        const singular = text.endsWith('s') ? text.slice(0, -1) : text;
        if (!relativeUnits.includes(singular)) throw new RangeError('Invalid unit argument for format() \'' + text + '\'');
        return singular;
    }
    function RelativeTimeFormat(value, settings) {
        if (!new.target) throw new TypeError("Constructor Intl.RelativeTimeFormat requires 'new'");
        const requested = locales(value), opts = options(settings);
        choice(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit');
        if (opts.numberingSystem !== undefined) String(opts.numberingSystem);
        const locale = requested.filter(tag => service('supported', tag))[0] || 'en-US';
        const style = choice(opts, 'style', ['long', 'short', 'narrow'], 'long');
        const numeric = choice(opts, 'numeric', ['always', 'auto'], 'always');
        relatives.set(this, {locale, style, numeric});
    }
    function relative(r, value, unit, parts) {
        const n = Number(value);
        if (!Number.isFinite(n)) throw new RangeError('Invalid number value');
        const singular = singularUnit(unit);
        const result = service('relative', unicodeExtension(r.locale).base, n, singular, r.style, +(r.numeric === 'auto'), parts);
        if (parts) for (const part of result) if (part.type !== 'literal') part.unit = singular;
        return result;
    }
    RelativeTimeFormat.prototype.format = function(value, unit) {return relative(record(relatives, this), value, unit, 0)};
    RelativeTimeFormat.prototype.formatToParts = function(value, unit) {return relative(record(relatives, this), value, unit, 1)};
    RelativeTimeFormat.prototype.resolvedOptions = function() {
        const r = record(relatives, this);
        return {locale: r.locale, style: r.style, numeric: r.numeric, numberingSystem: 'latn'};
    };
    RelativeTimeFormat.supportedLocalesOf = supported;

    // JSListFormat: ICU ListFormatter for and/or/unit lists.
    function ListFormat(value, settings) {
        if (!new.target) throw new TypeError("Constructor Intl.ListFormat requires 'new'");
        const requested = locales(value), opts = optionsObject(settings);
        choice(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit');
        const locale = requested.filter(tag => service('supported', tag))[0] || 'en-US';
        const type = choice(opts, 'type', ['conjunction', 'disjunction', 'unit'], 'conjunction');
        const style = choice(opts, 'style', ['long', 'short', 'narrow'], 'long');
        lists.set(this, {locale, type, style});
    }
    function stringList(iterable) {
        const items = [];
        if (iterable === undefined) return items;
        for (const item of iterable) {
            if (typeof item !== 'string') throw new TypeError('Iterable yielded ' + String(item) + ' which is not a string');
            items.push(item);
        }
        return items;
    }
    function list(r, iterable, parts) {
        return service('list', unicodeExtension(r.locale).base, r.type, r.style, parts, ...stringList(iterable));
    }
    ListFormat.prototype.format = function(iterable) {return list(record(lists, this), iterable, 0)};
    ListFormat.prototype.formatToParts = function(iterable) {return list(record(lists, this), iterable, 1)};
    ListFormat.prototype.resolvedOptions = function() {return {...record(lists, this)}};
    ListFormat.supportedLocalesOf = supported;

    // JSDisplayNames: CLDR language/region/script names.
    const dateTimeFields = ['era', 'year', 'quarter', 'month', 'weekOfYear', 'weekday', 'day', 'dayPeriod', 'hour', 'minute', 'second', 'timeZoneName'];
    function DisplayNames(value, settings) {
        if (!new.target) throw new TypeError("Constructor Intl.DisplayNames requires 'new'");
        const requested = locales(value), opts = optionsObject(settings);
        choice(opts, 'localeMatcher', ['lookup', 'best fit'], 'best fit');
        const locale = requested.filter(tag => service('supported', tag))[0] || 'en-US';
        const style = choice(opts, 'style', ['narrow', 'short', 'long'], 'long');
        const type = choice(opts, 'type', ['language', 'region', 'script', 'currency', 'calendar', 'dateTimeField'], undefined);
        if (type === undefined) throw new TypeError('Required option type is missing');
        const fallback = choice(opts, 'fallback', ['code', 'none'], 'code');
        const languageDisplay = choice(opts, 'languageDisplay', ['dialect', 'standard'], 'dialect');
        const resolved = {locale, style, type, fallback};
        if (type === 'language') resolved.languageDisplay = languageDisplay;
        displays.set(this, resolved);
    }
    // ECMA-402 CanonicalCodeForDisplayNames.
    function displayCode(type, code) {
        const invalid = () => new RangeError('Invalid code : ' + code);
        switch (type) {
        case 'language': {
            // A unicode_language_id: a valid tag without extensions.
            if (/(^|-)[A-Za-z0-9](-|$)/.test(code)) throw invalid();
            try {return new IntrinsicLocale(code).toString()} catch (error) {throw invalid()}
        }
        case 'region':
            if (!/^([A-Za-z]{2}|[0-9]{3})$/.test(code)) throw invalid();
            return code.toUpperCase();
        case 'script':
            if (!/^[A-Za-z]{4}$/.test(code)) throw invalid();
            return code[0].toUpperCase() + code.slice(1).toLowerCase();
        case 'currency':
            if (!/^[A-Za-z]{3}$/.test(code)) throw invalid();
            return code.toUpperCase();
        case 'calendar':
            if (!/^[A-Za-z0-9]{3,8}(-[A-Za-z0-9]{3,8})*$/.test(code)) throw invalid();
            return code.toLowerCase();
        default:
            if (!dateTimeFields.includes(code)) throw invalid();
            return code;
        }
    }
    DisplayNames.prototype.of = function(value) {
        const r = record(displays, this);
        const code = displayCode(r.type, String(value));
        const name = service('display', unicodeExtension(r.locale).base, r.type, code, r.style, r.languageDisplay || 'dialect');
        if (name !== undefined) return name;
        return r.fallback === 'code' ? code : undefined;
    };
    DisplayNames.prototype.resolvedOptions = function() {return {...record(displays, this)}};
    DisplayNames.supportedLocalesOf = supported;

    for (const [name, constructor] of Object.entries({NumberFormat, DateTimeFormat, PluralRules, Segmenter, Collator, RelativeTimeFormat, ListFormat, DisplayNames})) {
        Object.defineProperty(constructor.prototype, Symbol.toStringTag, {value:'Intl.' + name, configurable:true});
        Object.defineProperty(Intl, name, {value:constructor, writable:true, configurable:true});
    }
    Object.defineProperty(Intl, 'getCanonicalLocales', {value:locales, writable:true, configurable:true});
    // Intl.supportedValuesOf (Intl::SupportedValuesOf): the values this
    // implementation accepts.
    function supportedValuesOf(key) {
        switch (String(key)) {
        case 'calendar': return ['gregory'];
        case 'collation': return [];
        case 'currency': return [];
        case 'numberingSystem': return ['latn'];
        case 'timeZone': return service('zones').split(',');
        case 'unit': return [];
        default: throw new RangeError('Invalid key : ' + String(key));
        }
    }
    Object.defineProperty(Intl, 'supportedValuesOf', {value:supportedValuesOf, writable:true, configurable:true});

    // Locale-sensitive prototype methods.
    const cachedFormats = new Map();
    function cached(key, create) {
        let value = cachedFormats.get(key);
        if (!value) {value = create(); cachedFormats.set(key, value)}
        return value;
    }
    function dateLocaleMethod(required, defaults) {
        return function(value, settings) {
            const x = dateValue.call(this);
            if (Number.isNaN(x)) return 'Invalid Date';
            const formatter = value === undefined && settings === undefined
                ? cached('date:' + required + ':' + defaults, () => createDateTimeFormat(undefined, undefined, required, defaults))
                : createDateTimeFormat(value, settings, required, defaults);
            return formatter.format(x);
        };
    }
    const methods = {
        toLocaleString: dateLocaleMethod('any', 'all'),
        toLocaleDateString: dateLocaleMethod('date', 'date'),
        toLocaleTimeString: dateLocaleMethod('time', 'time'),
    };
    function install(target, name, fn) {
        Object.defineProperty(fn, 'name', {value: name, configurable: true});
        Object.defineProperty(fn, 'length', {value: 0, configurable: true});
        Object.defineProperty(target, name, {value: fn, writable: true, configurable: true});
    }
    for (const name in methods) install(Date.prototype, name, methods[name]);
    install(Number.prototype, 'toLocaleString', function(value, settings) {
        const x = numberValue.call(this);
        const formatter = value === undefined && settings === undefined
            ? cached('number', () => new NumberFormat())
            : new NumberFormat(value, settings);
        return formatter.format(x);
    });
    if (bigintValue) install(BigInt.prototype, 'toLocaleString', function(value, settings) {
        const x = bigintValue.call(this);
        const formatter = value === undefined && settings === undefined
            ? cached('number', () => new NumberFormat())
            : new NumberFormat(value, settings);
        return formatter.format(x);
    });
    const localeCompare = function(that, value, settings) {
        if (this === undefined || this === null) throw new TypeError('String.prototype.localeCompare called on null or undefined');
        const s = String(this), t = String(that);
        const collator = value === undefined && settings === undefined
            ? cached('collator', () => new Collator())
            : new Collator(value, settings);
        return collator.compare(s, t);
    };
    install(String.prototype, 'localeCompare', localeCompare);
    Object.defineProperty(String.prototype.localeCompare, 'length', {value: 1, configurable: true});
})
