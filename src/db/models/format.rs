use comfy_table::{Cell, Table};
use std::io;

pub(super) const TABLE_FORMAT: &str = "||--+-++|    ++++++";

pub(crate) trait DisplayTable {
    const HEADER: &'static [&'static str];

    fn build(&self, table: &mut Table);
    fn print(&self) {
        self.print_with_header(Self::HEADER)
    }
    fn print_with_header(&self, header: &'static [&'static str]) {
        self.write_with_header(io::stdout(), header)
            .expect("could not write to stdout");
    }
    fn write_with_header(
        &self,
        mut w: impl io::Write,
        header: &'static [&'static str],
    ) -> Result<(), io::Error> {
        // generate table
        let mut table = Table::new();
        table
            .load_preset(TABLE_FORMAT)
            .set_table_width(80)
            .set_header(header);
        // add rows from the vector
        self.build(&mut table);
        // print a blank line
        writeln!(w)?;
        // indent each row by two spaces
        for line in table.to_string().split('\n') {
            writeln!(w, "  {}", line)?;
        }
        // print a blank line
        writeln!(w)?;
        Ok(())
    }
}

impl<T: DisplayTable> DisplayTable for Vec<T> {
    const HEADER: &'static [&'static str] = T::HEADER;

    fn build(&self, table: &mut Table) {
        self.iter().for_each(|obj| obj.build(table));
    }
}

impl DisplayTable for super::Request {
    const HEADER: &'static [&'static str] = &["name", "method", "url", "headers", "body?"];

    fn build(&self, table: &mut Table) {
        let headers = self
            .headers
            .iter()
            .map(|(k, v)| k.to_string() + ": " + v.as_str())
            .fold(String::new(), |s, h| s + h.as_str() + "\n");
        let headers = headers.trim();
        table.add_row([
            &self.name,
            self.method.as_ref(),
            &self.url.to_string(),
            headers,
            self.body.as_ref().map(|b| b.kind()).unwrap_or_default(),
        ]);
    }
}

impl DisplayTable for super::Environment {
    const HEADER: &'static [&'static str] = &["environment"];

    fn build(&self, table: &mut Table) {
        table.add_row([&self.name]);
    }
}

impl DisplayTable for super::Variable {
    const HEADER: &'static [&'static str] = &["id", "name", "environment", "value", "source"];

    fn build(&self, table: &mut Table) {
        // A secret shows as its tag, never its value.
        let value = match (&self.secret_id, self.is_secret) {
            (Some(id), true) => super::secret::tag_cell(id),
            (None, true) => Cell::new("[secret]"),
            (_, false) => Cell::new(self.value.as_deref().unwrap_or("")),
        };
        table.add_row(vec![
            Cell::new(self.id.map(|id| id.to_string()).unwrap_or_default()),
            Cell::new(&self.name),
            Cell::new(&self.env.name),
            value,
            Cell::new(&self.source),
        ]);
    }
}

impl DisplayTable for &str {
    const HEADER: &'static [&'static str] = &[];
    fn build(&self, table: &mut Table) {
        table.add_row([self]);
    }
}

impl DisplayTable for (&str, &str) {
    const HEADER: &'static [&'static str] = &[];
    fn build(&self, table: &mut Table) {
        table.add_row([self.0, self.1]);
    }
}

impl DisplayTable for String {
    const HEADER: &'static [&'static str] = &[];
    fn build(&self, table: &mut Table) {
        table.add_row([&self]);
    }
}

impl DisplayTable for (String, String) {
    const HEADER: &'static [&'static str] = &[];
    fn build(&self, table: &mut Table) {
        table.add_row([&self.0, &self.1]);
    }
}
