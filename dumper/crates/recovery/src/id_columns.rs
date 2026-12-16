use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use protocol::naming::{primary_key_name, snake_case};

const ID_COLUMN_SUFFIX: &str = "ID";
const PRIMARY_KEY_COLUMN: &str = "ID";

#[derive(Default)]
pub struct IdColumns {
    columns: Vec<IdColumn>,
    columns_by_value: HashMap<u64, Vec<usize>>,
}

pub struct IdColumn {
    pub table: String,
    pub column: String,
    pub field_name: String,
    pub value_count: usize,
}

impl IdColumns {
    pub fn add_table(&mut self, table: &str, row_class: &str, rows: &[Value]) {
        for (column, values) in id_columns_of(rows) {
            let index = self.columns.len();

            for &value in &values {
                self.columns_by_value.entry(value).or_default().push(index);
            }

            self.columns.push(IdColumn {
                table: table.to_owned(),
                field_name: field_name(row_class, &column),
                column,
                value_count: values.len(),
            });
        }
    }

    pub fn merged(mut self, other: Self) -> Self {
        let offset = self.columns.len();

        for (value, columns) in other.columns_by_value {
            let shifted = columns.into_iter().map(|column| column + offset);

            self.columns_by_value.entry(value).or_default().extend(shifted);
        }

        self.columns.extend(other.columns);

        self
    }

    pub fn len(&self) -> usize {
        self.columns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn containing(&self, values: &BTreeSet<u64>) -> Vec<&IdColumn> {
        let mut hits: BTreeMap<usize, usize> = BTreeMap::new();

        for value in values {
            let Some(columns) = self.columns_by_value.get(value) else {
                return Vec::new();
            };

            for &column in columns {
                *hits.entry(column).or_default() += 1;
            }
        }

        hits.into_iter()
            .filter(|&(_, count)| count == values.len())
            .map(|(column, _)| &self.columns[column])
            .collect()
    }
}

fn id_columns_of(rows: &[Value]) -> BTreeMap<String, BTreeSet<u64>> {
    let mut columns: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    let fields = rows.iter().filter_map(Value::as_object).flatten();

    for (column, value) in fields {
        if !column.ends_with(ID_COLUMN_SUFFIX) {
            continue;
        }

        let values = columns.entry(column.clone()).or_default();

        match value {
            Value::Number(number) => values.extend(number.as_u64()),
            Value::Array(items) => values.extend(items.iter().filter_map(Value::as_u64)),
            _ => {}
        }
    }

    columns.retain(|_, values| {
        values.remove(&0);
        !values.is_empty()
    });

    columns
}

fn field_name(row_class: &str, column: &str) -> String {
    if column != PRIMARY_KEY_COLUMN {
        return snake_case(column);
    }

    primary_key_name(row_class)
}
