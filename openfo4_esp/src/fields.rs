use std::collections::VecDeque;
use std::fmt::Debug;
use std::ops::{Deref, DerefMut};

use bytes::Buf;

use crate::{Decode, FormError, Text};

#[derive(Clone, Debug)]
pub(crate) struct FieldMap<'a> {
    fields: VecDeque<Field<'a>>,
}

impl<'a> FieldMap<'a> {
    pub(crate) fn new(mut buf: &'a [u8]) -> Result<Self, FormError> {
        let mut fields = VecDeque::new();
        let mut predecing_xxxx_value = None;
        while buf.has_remaining() {
            let mut header = FieldHeader::decode(&mut buf)?;

            // If the preceding field has key XXXX, size on the current
            // field will be 0 and the size is instead stored inside
            // the XXXX field.
            if header.key.0 == *b"XXXX" {
                let value = buf.get(..header.size).ok_or(FormError::Eof)?;
                buf = &buf[header.size..];

                let size = u32::decode(value).unwrap();
                predecing_xxxx_value = Some(size);

                continue;
            }

            if let Some(size) = predecing_xxxx_value
                && header.size == 0
            {
                header.size = size as usize;
                predecing_xxxx_value = None;
            }

            let value = buf.get(..header.size).ok_or(FormError::Eof)?;
            buf = &buf[header.size..];

            fields.push_back(Field {
                key: header.key,
                value,
            });
        }

        Ok(Self { fields })
    }

    pub(crate) fn next_key(&self) -> Option<Text<4>> {
        self.fields.front().map(|f| f.key)
    }

    pub(crate) fn next_keys(&self) -> impl Iterator<Item = Text<4>> + '_ {
        self.fields.iter().map(|v| v.key)
    }

    /// Consumes the next field if it has the given key. Returns `None` if the next field does not
    /// match the given key.
    pub(crate) fn consume<T>(&mut self, key: Text<4>) -> Result<Option<T>, FormError>
    where
        T: Decode,
    {
        let Some(index) = self.fields.iter().position(|f| f.key == key) else {
            return Ok(None);
        };

        let field = self.fields.remove(index).unwrap();
        T::decode(field.value).map(Some)
    }

    pub(crate) fn consume_next<T>(&mut self, key: Text<4>) -> Result<Option<T>, FormError>
    where
        T: Decode,
    {
        // This is somewhat like Vec::pop_if, but for VecDeque.
        if self.fields.front().is_none_or(|f| f.key != key) {
            return Ok(None);
        }
        let field = self.fields.pop_front().unwrap();

        T::decode(field.value).map(Some)
    }
}

pub(crate) trait Read: Sized {
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError>;

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError>;
}

impl<T> Read for T
where
    T: Decode,
{
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        Option::<T>::read(map, key)?.ok_or(FormError::MissingFieldText(key))
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        Option::<T>::read_next(map, key)?.ok_or(FormError::MissingFieldText(key))
    }
}

impl<T> Read for Option<T>
where
    T: Decode,
{
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        map.consume(key)
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        map.consume_next(key)
    }
}

impl<T> Read for Vec<T>
where
    T: Decode,
{
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        let mut fields = Vec::new();
        while let Some(field) = map.consume(key)? {
            fields.push(field);
        }

        Ok(fields)
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        let mut fields = Vec::new();
        while let Some(field) = map.consume_next(key)? {
            fields.push(field);
        }

        Ok(fields)
    }
}

/// An array of fields encoded as separate fields with the same key.
#[derive(Clone, Debug)]
pub struct SubRecordArray<T>(pub Vec<T>);

impl<T> Read for SubRecordArray<T>
where
    T: Read,
{
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        let mut elems = Vec::new();
        while map.next_keys().any(|k| k == key) {
            let elem = T::read(map, key)?;
            elems.push(elem);
        }

        Ok(Self(elems))
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        let mut elems = Vec::new();
        while map.next_key().is_some_and(|k| k == key) {
            let elem = T::read_next(map, key)?;
            elems.push(elem);
        }

        Ok(Self(elems))
    }
}

impl<T> Default for SubRecordArray<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Deref for SubRecordArray<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> DerefMut for SubRecordArray<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<T> IntoIterator for SubRecordArray<T> {
    type IntoIter = <Vec<T> as IntoIterator>::IntoIter;
    type Item = T;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// A partial subrecord that is entered with a marker field.
///
/// For example there are commonly `MNAM` and `FNAM` fields for male and female respectively, which
/// then both contain the same fields.
///
/// This type can be used to detect a marker field and continue parsing at the correct location or
/// skip the section.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SubRecordSection<T>(pub T);

impl<T> Read for Option<SubRecordSection<T>>
where
    T: Read,
{
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        match map.consume::<()>(key)? {
            Some(_) => {
                let section = T::read(map, key)?;
                Ok(Some(SubRecordSection(section)))
            }
            None => Ok(None),
        }
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        match map.consume_next::<()>(key)? {
            Some(_) => {
                let section = T::read_next(map, key)?;
                Ok(Some(SubRecordSection(section)))
            }
            None => Ok(None),
        }
    }
}

/// Reads `T` if a the next key is matching. The key is not consumed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SubField<T>(pub T);

impl<T> Read for Option<SubField<T>>
where
    T: Read,
{
    fn read(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        match map.next_key() {
            Some(next_key) if next_key == key => {
                let section = T::read(map, key)?;
                Ok(Some(SubField(section)))
            }
            None | Some(_) => Ok(None),
        }
    }

    fn read_next(map: &mut FieldMap, key: Text<4>) -> Result<Self, FormError> {
        match map.next_key() {
            Some(next_key) if next_key == key => {
                let section = T::read_next(map, key)?;
                Ok(Some(SubField(section)))
            }
            None | Some(_) => Ok(None),
        }
    }
}

impl<T> Deref for SubField<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> DerefMut for SubField<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Copy, Clone, Debug)]
struct FieldHeader {
    key: Text<4>,
    size: usize,
}

impl Decode for FieldHeader {
    fn decode<B>(mut buf: B) -> Result<Self, FormError>
    where
        B: Buf,
    {
        let key = Text::<4>::decode(&mut buf)?;
        let size = u16::decode(&mut buf)?;
        Ok(Self {
            key,
            size: size.into(),
        })
    }
}

#[derive(Copy, Clone, Debug)]
struct Field<'a> {
    key: Text<4>,
    value: &'a [u8],
}
