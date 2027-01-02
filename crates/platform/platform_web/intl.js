// The outer worker owns these ECMA-402 intrinsics and its bounded formatter
// cache. Rechrom page scripts never receive references to either one.
export function intlImports(memory) {
  const cache = new Map();
  const decoder = new TextDecoder('utf-8', { ignoreBOM: true });
  const encoder = new TextEncoder();
  const read = (p, n) => decoder.decode(new Uint8Array(memory.buffer, p, n).slice());
  function formatter(Type, locale, options) {
    const key = JSON.stringify([Type.name, locale, options]);
    let value = cache.get(key);
    if (!value) {
      value = new Type(locale, options);
      if (cache.size >= 64) cache.delete(cache.keys().next().value);
      cache.set(key, value);
    }
    return value;
  }
  function write(ptr, cap, produce) {
    try {
      const result = produce();
      if (result === undefined) return 0;
      const bytes = encoder.encode(result);
      if (bytes.length <= cap) new Uint8Array(memory.buffer, ptr, cap).set(bytes);
      return bytes.length;
    } catch (error) {
      if (error instanceof RangeError || error instanceof TypeError) return 0;
      throw error;
    }
  }
  const encodeParts = parts => parts.flatMap(p => [p.type, p.value]).join('\0');
  const tag = (p, n) => read(p, n).replaceAll('_', '-') || 'und';
  return {
    locale_record(p, n, operation, out, cap) {
      return write(out, cap, () => {
        // V8 js-locale.cc:193-195,326-445. Parse the actual JS input, not
        // the ICU service tag (which normalizes underscores and empty input).
        let locale = new Intl.Locale(read(p, n));
        if (operation === 1) locale = locale.maximize();
        if (operation === 2) locale = locale.minimize();
        return [locale.toString(), locale.baseName, locale.language,
          locale.script, locale.region].join('\0');
      });
    },
    format_list(p, n, kind, k, style, s, ptr, count, out, cap) {
      return write(out, cap, () => {
        const fmt = formatter(Intl.ListFormat, tag(p, n), {type: read(kind, k), style: read(style, s)});
        const spans = new Uint32Array(memory.buffer, ptr >>> 0, count * 2);
        const items = Array.from({length: count}, (_, i) => read(spans[i * 2], spans[i * 2 + 1]));
        const parts = fmt.formatToParts(items);
        // Some hosts omit zero-length elements. Only return indices for
        // element fields: item text can itself contain the NUL separator.
        let index = 0;
        for (const part of parts) {
          if (part.type !== 'element') continue;
          while (items[index] === '' && part.value !== '') ++index;
          if (part.value !== items[index]) return undefined;
          part.value = String(index++);
        }
        return encodeParts(parts) || '-';
      });
    },
    // CurrencyDigits is independent of the locale. Let the same ICU data
    // drive resolvedOptions and formatToParts (js-number-format.cc:315-326).
    currency_digits(code, n) {
      const currency = read(code, n);
      return formatter(Intl.NumberFormat, 'en', {style: 'currency', currency})
        .resolvedOptions().minimumFractionDigits;
    },
    format_number(p, n, value, percent, compact, group, g, sign, s,
                  minInt, minFrac, maxFrac, minSig, maxSig, compactDefault,
                  code, codeLen, display, displayLen, accounting, out, cap) {
      return write(out, cap, () => {
        const grouping = read(group, g);
        const options = {
          style: percent ? 'percent' : 'decimal',
          useGrouping: grouping === 'never' ? false : grouping,
          signDisplay: read(sign, s),
          minimumIntegerDigits: minInt,
        };
        if (codeLen) {
          options.style = 'currency';
          options.currency = read(code, codeLen);
          options.currencyDisplay = read(display, displayLen);
          options.currencySign = accounting ? 'accounting' : 'standard';
        }
        if (compact) {
          options.notation = 'compact';
          options.compactDisplay = compact === 2 ? 'long' : 'short';
        }
        // Supplying any digit limits disables the host's compact defaults.
        if (maxSig) {
          options.minimumSignificantDigits = minSig;
          options.maximumSignificantDigits = maxSig;
        } else if (!compactDefault) {
          options.minimumFractionDigits = minFrac;
          options.maximumFractionDigits = maxFrac;
        }
        return encodeParts(formatter(Intl.NumberFormat, tag(p, n), options).formatToParts(value));
      });
    },
    plural_rules(p, n, ordinal, categories, value, minimum, maximum, out, cap) {
      return write(out, cap, () => {
        const options = {type: ordinal ? 'ordinal' : 'cardinal'};
        if (!categories) {
          options.minimumFractionDigits = minimum;
          options.maximumFractionDigits = maximum;
        }
        const rules = formatter(Intl.PluralRules, tag(p, n), options);
        return categories ? rules.resolvedOptions().pluralCategories.join(',') : rules.select(value);
      });
    },
    supported(p, n) {
      try { return Intl.DateTimeFormat.supportedLocalesOf(tag(p, n)).length; }
      catch { return 0; }
    },
    words(p, n, src, len, out) {
      if (!Intl.Segmenter) return 0;
      let segmenter;
      try { segmenter = formatter(Intl.Segmenter, tag(p, n), {granularity: 'word'}); }
      catch { return 0; }
      // Preserve lone surrogates and the original UTF-16 indices.
      const units = new Uint16Array(memory.buffer, src, len);
      let text = '';
      for (let i = 0; i < len; i += 4096) text += String.fromCharCode(...units.subarray(i, i + 4096));
      const result = new Uint32Array(memory.buffer, out, len);
      let count = 0;
      for (const {index, segment, isWordLike} of segmenter.segment(text)) {
        const kind = !isWordLike ? 0 : /^\p{Nd}/u.test(segment) ? 2 : 1;
        result[count++] = (index + segment.length) * 4 + kind;
      }
      return count;
    },
    compare(p, n, a, al, b, bl, sensitivity, punctuation) {
      try {
        const cmp = formatter(Intl.Collator, tag(p, n), {
          sensitivity: ['base', 'accent', 'variant', 'case'][sensitivity],
          ignorePunctuation: !!punctuation,
        });
        return Math.sign(cmp.compare(read(a, al), read(b, bl)));
      } catch { return 2; }
    },
    date(p, n, ms, offset, f, fn, length, precision, year, zone, out, cap, twoDigitMonth, twoDigitDay, twoDigitHour) {
      return write(out, cap, () => {
        const locale = tag(p, n), fields = read(f, fn);
        // Use the offset supplied by the engine, including historical offsets
        // and transitions. An independent name provider can replace this field.
        const options = {timeZone: 'UTC'};
        if (fields.includes('y')) options.year = year === 1 ? '2-digit' : 'numeric';
        if (year === 2) options.era = 'short';
        if (fields.includes('m')) options.month = twoDigitMonth ? '2-digit' : ['numeric', 'short', 'long'][length];
        if (fields.includes('d')) options.day = twoDigitDay ? '2-digit' : 'numeric';
        if (fields.includes('e')) options.weekday = length === 2 ? 'long' : 'short';
        if (precision >= 1) options.hour = twoDigitHour ? '2-digit' : 'numeric';
        if (precision >= 2) options.minute = '2-digit';
        if (precision >= 3) options.second = '2-digit';
        if (precision > 3) options.fractionalSecondDigits = precision - 3;
        if (zone) options.timeZoneName = zone === 1 ? 'shortOffset' : 'longOffset';
        const pad = n => String(n).padStart(2, '0');
        const seconds = Math.abs(offset);
        const hours = Math.floor(seconds / 3600), minutes = Math.floor(seconds / 60) % 60;
        const sign = offset < 0 ? '-' : '+';
        if (zone && offset && !(seconds % 60)) {
          // Fixed-offset zone IDs are available on recent ECMA-402 hosts.
          try {
            const timeZone = sign + pad(hours) + ':' + pad(minutes);
            return encodeParts(formatter(Intl.DateTimeFormat, locale, {...options, timeZone}).formatToParts(ms));
          } catch (e) { if (!(e instanceof RangeError)) throw e; }
        }
        const parts = formatter(Intl.DateTimeFormat, locale, options).formatToParts(ms + offset * 1000);
        if (zone && offset) {
          const name = parts.find(part => part.type === 'timeZoneName');
          if (name) name.value = 'GMT' + sign + (zone === 2 ? pad(hours) : hours)
            + (zone === 2 || minutes || seconds % 60 ? ':' + pad(minutes) : '')
            + (seconds % 60 ? ':' + pad(seconds % 60) : '');
        }
        return encodeParts(parts);
      });
    },
    relative(p, n, value, u, un, s, sn, auto, out, cap) {
      return write(out, cap, () => encodeParts(formatter(Intl.RelativeTimeFormat, tag(p, n), {
        style: read(s, sn), numeric: auto ? 'auto' : 'always',
      }).formatToParts(value, read(u, un))));
    },
    display(p, n, kind, c, cn, style, out, cap) {
      return write(out, cap, () => formatter(Intl.DisplayNames, tag(p, n), {
        type: ['region', 'script', 'language', 'language', 'currency', 'calendar', 'dateTimeField'][kind],
        languageDisplay: kind === 3 ? 'standard' : 'dialect',
        style: ['long', 'short', 'narrow'][style], fallback: 'none',
      }).of(read(c, cn)));
    },
    zone_offset(z, zn, ms) {
      // Compare numeric wall-clock fields, never localized GMT labels.
      // Include seconds for historical offsets and use UTC getters for
      // negative timestamps and years 0..99 (Date.UTC remaps those years).
      const unavailable = -2147483648; // i32::MIN, distinct from UTC
      try {
        const fmt = formatter(Intl.DateTimeFormat, 'en-GB', {
          timeZone: read(z, zn), calendar: 'gregory', numberingSystem: 'latn',
          day: 'numeric', hourCycle: 'h23', hour: 'numeric', minute: 'numeric', second: 'numeric',
        });
        let day, hour, minute, second;
        for (const part of fmt.formatToParts(ms)) {
          if (part.type === 'day') day = Number(part.value);
          if (part.type === 'hour') hour = Number(part.value);
          if (part.type === 'minute') minute = Number(part.value);
          if (part.type === 'second') second = Number(part.value);
        }
        const utc = new Date(ms);
        // IANA offsets are less than one day. A larger day-number gap
        // crosses a month boundary (31 -> 1 or 1 -> 31).
        const delta = day - utc.getUTCDate();
        const days = delta > 1 ? -1 : delta < -1 ? 1 : delta;
        const hours = days * 24 + hour - utc.getUTCHours();
        const offset = (hours * 60 + minute - utc.getUTCMinutes()) * 60 + second - utc.getUTCSeconds();
        return Number.isInteger(offset) ? offset : unavailable;
      } catch (error) {
        if (error instanceof RangeError || error instanceof TypeError) return unavailable;
        throw error;
      }
    },
    zone_name(p, n, z, zn, ms, style, out, cap) {
      return write(out, cap, () => formatter(Intl.DateTimeFormat, tag(p, n), {
        timeZone: read(z, zn), timeZoneName: ['short', 'long', 'shortGeneric', 'longGeneric'][style],
        hour: 'numeric',
      }).formatToParts(ms).find(part => part.type === 'timeZoneName')?.value);
    },
  };
}
