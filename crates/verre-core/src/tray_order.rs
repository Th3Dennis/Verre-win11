// Order of the tray icons, kept as a list of keys: the GUID of an icon, or the path of its app and its id.
// Ids and paths can change with a restart or an update of the app, then the file name finds the entry again.

pub fn key(path: &str, id: u32) -> String {
    format!("{}|{id}", path.to_lowercase())
}

fn file_name(key: &str) -> Option<&str> {
    let (path, _) = key.rsplit_once('|')?;
    path.rsplit('\\').next().filter(|name| !name.is_empty())
}

// The entry in order for each key, no entry is used twice
fn entries(order: &[String], keys: &[String]) -> Vec<Option<usize>> {
    let mut used = vec![false; order.len()];
    let mut found = vec![None; keys.len()];
    let same = |a: &String, b: &String| a == b;
    let same_file = |a: &String, b: &String| {
        let name = file_name(a);
        name.is_some() && name == file_name(b)
    };
    let passes: [&dyn Fn(&String, &String) -> bool; 2] = [&same, &same_file];
    for matches in passes {
        for (key, entry) in keys.iter().zip(&mut found) {
            if entry.is_none() {
                *entry = (0..order.len()).find(|&i| !used[i] && matches(&order[i], key));
                if let Some(i) = *entry {
                    used[i] = true;
                }
            }
        }
    }
    found
}

// Indices of keys in display order, unknown ones stay behind the known ones as they came
pub fn arrange(order: &[String], keys: &[String]) -> Vec<usize> {
    let entries = entries(order, keys);
    let mut indices: Vec<usize> = (0..keys.len()).collect();
    indices.sort_by_key(|&i| entries[i].unwrap_or(usize::MAX));
    indices
}

// The new order after the shown icons were rearranged, apps that are not running keep their place
pub fn merge(order: &[String], shown: &[String]) -> Vec<String> {
    let mut places: Vec<usize> = entries(order, shown).into_iter().flatten().collect();
    places.sort_unstable();
    let mut merged = order.to_vec();
    let mut shown = shown.iter().cloned();
    for (place, key) in places.into_iter().zip(&mut shown) {
        merged[place] = key;
    }
    merged.extend(shown);
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    fn arranged(order: &[&str], keys: &[&str]) -> Vec<String> {
        let keys = list(keys);
        arrange(&list(order), &keys)
            .into_iter()
            .map(|i| keys[i].clone())
            .collect()
    }

    #[test]
    fn known_icons_follow_the_order_and_new_ones_come_last() {
        assert_eq!(arranged(&[], &["b", "a"]), ["b", "a"]);
        assert_eq!(
            arranged(&["a", "gone", "b"], &["new2", "b", "new1", "a"]),
            ["a", "b", "new2", "new1"]
        );
    }

    #[test]
    fn changed_ids_and_paths_still_match() {
        let order = [r"c:\apps\1.0\a.exe|5", "{guid}", r"c:\b.exe|1"];
        let keys = [r"c:\b.exe|1", "{guid}", r"c:\apps\1.1\a.exe|9"];
        assert_eq!(arranged(&order, &keys), [keys[2], keys[1], keys[0]]);
        assert_eq!(merge(&list(&order), &list(&keys)), keys);
    }

    #[test]
    fn exact_keys_win_over_the_file_name() {
        let order = [r"c:\a.exe|1", r"c:\a.exe|2"];
        let keys = [r"c:\a.exe|2", r"c:\a.exe|1"];
        assert_eq!(arranged(&order, &keys), [keys[1], keys[0]]);
        assert_eq!(
            arranged(&order, &[r"c:\a.exe|3", r"c:\a.exe|1"]),
            [r"c:\a.exe|1", r"c:\a.exe|3"]
        );
    }

    #[test]
    fn keys_without_a_path_need_an_exact_match() {
        assert_eq!(arranged(&["|1", "x|2"], &["|2", "x|2"]), ["x|2", "|2"]);
    }

    #[test]
    fn merging_keeps_apps_that_are_not_running() {
        let order = list(&["a", "gone", "b", "c"]);
        let merged = merge(&order, &list(&["c", "a", "b"]));
        assert_eq!(merged, ["c", "gone", "a", "b"]);
        assert_eq!(
            merge(&list(&["a", "gone"]), &list(&["new", "a"])),
            ["new", "gone", "a"]
        );
    }

    #[test]
    fn key_ignores_case() {
        assert_eq!(key(r"C:\Apps\A.exe", 3), r"c:\apps\a.exe|3");
    }
}
