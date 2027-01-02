//! Arabic words after a number: one, two, a few and many things have a form each.

struct Noun {
    /// The form written in `translations.txt`, used for 0, 100 and the like.
    one: &'static str,
    /// The word with "one" after it.
    single: &'static str,
    /// Two things, which need no number.
    two: &'static str,
    /// The same after a preposition.
    of_two: &'static str,
    /// From 3 to 10.
    few: &'static str,
    /// From 11 to 99.
    many: &'static str,
}

const fn noun(
    one: &'static str,
    single: &'static str,
    two: &'static str,
    of_two: &'static str,
    few: &'static str,
    many: &'static str,
) -> Noun {
    Noun {
        one,
        single,
        two,
        of_two,
        few,
        many,
    }
}

#[rustfmt::skip]
const NOUNS: [Noun; 9] = [
    noun("أغنية", "أغنية واحدة", "أغنيتان", "أغنيتين", "أغانٍ", "أغنية"),
    noun("ألبوم", "ألبوم واحد", "ألبومان", "ألبومين", "ألبومات", "ألبومًا"),
    noun("فنان", "فنان واحد", "فنانان", "فنانين", "فنانين", "فنانًا"),
    noun("دقيقة", "دقيقة واحدة", "دقيقتان", "دقيقتين", "دقائق", "دقيقة"),
    noun("ساعة", "ساعة واحدة", "ساعتان", "ساعتين", "ساعات", "ساعة"),
    noun("ثانية", "ثانية واحدة", "ثانيتان", "ثانيتين", "ثوانٍ", "ثانية"),
    noun("مرة", "مرة واحدة", "مرتان", "مرتين", "مرات", "مرة"),
    noun("يوم", "يوم واحد", "يومان", "يومين", "أيام", "يومًا"),
    noun("نجمة", "نجمة واحدة", "نجمتان", "نجمتين", "نجوم", "نجمة"),
];

/// Words that change the form of what follows them.
const PREPOSITIONS: [&str; 7] = ["قبل", "بعد", "على", "مع", "من", "كل", "بآخر"];

/// `value` with the noun that starts `after`, in the form its number asks for, and
/// what is left of `after`. `before` is the text that comes first.
pub(crate) fn counted<'a>(before: &str, value: &str, after: &'a str) -> Option<(String, &'a str)> {
    let number: u64 = value.parse().ok()?;
    let word = after.strip_prefix(' ')?;
    let end = word.find(|c: char| !c.is_alphabetic());
    let (word, rest) = word.split_at(end.unwrap_or(word.len()));
    let noun = NOUNS.iter().find(|noun| noun.one == word)?;
    let text = match (number, number % 100) {
        (1, _) => noun.single.to_string(),
        (2, _) => {
            let last = before.split_whitespace().next_back().unwrap_or_default();
            let after_preposition = before.ends_with(' ') && PREPOSITIONS.contains(&last);
            if after_preposition {
                noun.of_two.to_string()
            } else {
                noun.two.to_string()
            }
        }
        (_, 3..=10) => format!("{number} {}", noun.few),
        (_, 11..=99) => format!("{number} {}", noun.many),
        _ => format!("{number} {}", noun.one),
    };
    Some((text, rest))
}
