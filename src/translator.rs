use anyhow::{Result, anyhow};
use async_openai::{
    Client,
    config::Config,
    types::{
        ChatCompletionRequestSystemMessage, ChatCompletionRequestUserMessage,
        CreateChatCompletionRequestArgs, ResponseFormat, ResponseFormatJsonSchema,
    },
};
use futures::stream::{self, StreamExt};
use serde::Deserialize;
use serde_json::json;

use crate::srt::{Line, Subtitles};

#[derive(Debug, Clone)]
struct SubtitleChunk {
    pub index: usize,
    pub line: Line,
}

#[derive(Clone)]
struct TranslateChunk {
    pub context_before: Vec<Line>,
    pub chunk: Vec<SubtitleChunk>,
    pub context_after: Vec<Line>,
}

struct ChunkTranslateResult {
    pub subtitle: SubtitleChunk,
    pub translated_text: String,
}

#[derive(Deserialize)]
struct TranslateResponse {
    #[allow(unused)]
    index: usize, // make llm easier to order response
    text: String,
}

pub struct Translator<C: Config> {
    pub target_language: String,
    pub client: Client<C>,
    pub parallels: usize,
    pub chunk_size: usize,
    pub context_lines: usize,
    pub model: String,
    pub max_retry: usize,
}

impl<C: Config> Translator<C> {
    pub fn new(
        target_language: String,
        client: Client<C>,
        parallels: usize,
        chunk_size: usize,
        context_lines: usize,
        model: String,
        max_retry: usize,
    ) -> Self {
        Self {
            target_language,
            client: client,
            parallels,
            chunk_size,
            context_lines,
            model,
            max_retry,
        }
    }

    async fn translate_chunk(
        &self,
        chunk: TranslateChunk,
        retry: usize,
    ) -> Result<Vec<ChunkTranslateResult>> {
        let schema = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "index": {
                        "type": "integer"
                    },
                    "text": {
                        "type": "string"
                    }
                },
                "additionalProperties": false,
                "required": [
                    "index",
                    "text"
                ]
            }
        });
        let task = async |mut chunk: TranslateChunk| {
            let context_before_len = chunk.context_before.len();
            let context_after_len = chunk.context_after.len();
            let chunk_len = chunk.chunk.len();

            let mut content = String::new();
            let mut index = 1;

            for i in chunk.context_before {
                content += &format!("{}: {}\n", index, i.text);
                index += 1;
            }
            for i in &chunk.chunk {
                content += &format!("{}: {}\n", index, i.line.text);
                index += 1;
            }
            for i in chunk.context_after {
                content += &format!("{}: {}\n", index, i.text);
                index += 1;
            }

            let request = CreateChatCompletionRequestArgs::default()
                .model(self.model.as_str())
                .response_format(ResponseFormat::JsonSchema {
                    json_schema: ResponseFormatJsonSchema {
                        description: Some("Translate result, order by index".to_string()),
                        name: "translate result".to_string(),
                        schema: Some(schema.clone()),
                        strict: Some(true),
                    },
                })
                .messages([
                    ChatCompletionRequestSystemMessage::from(
                        "You are a translating expert.
Your context is the hole text giving to you while you are translating.
Blocks are separated by subtitle timeline, which is from a srt file.
Block does not mean sentence, so you are needed to break sentence by yourself.",
                    )
                    .into(),
                    ChatCompletionRequestUserMessage::from(format!(
                        "Translate the following text to {}\n{}",
                        self.target_language.as_str(),
                        content,
                    ))
                    .into(),
                ])
                .build()?;
            let response = self.client.chat().create(request).await?;
            for choice in response.choices {
                if let Some(content) = choice.message.content {
                    println!("{}", content);
                    let mut resp: Vec<TranslateResponse> = serde_json::from_str(&content)?;
                    let len = context_after_len + context_before_len + chunk_len;
                    if resp.len() != len {
                        return Err(anyhow!(
                            "Response chunk length not match: {} vs {}",
                            resp.len(),
                            len
                        ));
                    }
                    let mut result: Vec<_> = resp
                        .drain(context_before_len..(context_before_len + chunk_len))
                        .collect();
                    let mut res = Vec::new();
                    for _ in 0..result.len() {
                        res.push(ChunkTranslateResult {
                            subtitle: chunk.chunk.pop().unwrap(),
                            translated_text: result.pop().unwrap().text,
                        })
                    }
                    return Ok(res);
                }
            }
            Err(anyhow!("LLM doesn't give any response"))
        };
        let mut err = None;
        for _ in 0..retry {
            let result = task(chunk.clone()).await;
            if result.is_ok() {
                return result;
            } else {
                err = Some(result.err().unwrap());
                println!("Error occured: {}", err.as_ref().unwrap());
            }
        }
        if let Some(err) = err {
            return Err(anyhow!("Got {} after {} retries", err, retry));
        } else {
            return Err(anyhow!("Retry times can not be 0"));
        }
    }

    pub async fn translate(&self, input: Subtitles) -> Result<Subtitles> {
        let subtitle_lines_count = input.lines_count();
        let total_chuck_size = (subtitle_lines_count + self.chunk_size - 1) / self.chunk_size;

        let mut chunk_iter = input.lines().iter();
        let mut chunk_index = 0usize;

        let mut context_before;
        let mut context_after;
        let mut chunk;

        let mut chunks = Vec::new();
        let mut results = Vec::new();

        for _ in 0..=total_chuck_size {
            context_before = Vec::new();
            context_after = Vec::new();
            chunk = Vec::new();

            for i in (chunk_index as i128 - self.context_lines as i128)..chunk_index as i128 {
                if i >= 0
                    && let Some(line) = input.lines().get(i as usize)
                {
                    context_before.push(line.clone());
                }
            }
            for _ in 0..self.chunk_size {
                if let Some(line) = chunk_iter.next() {
                    chunk.push(SubtitleChunk {
                        index: chunk_index,
                        line: line.clone(),
                    });
                    chunk_index += 1;
                }
            }
            for i in chunk_index..(chunk_index + self.context_lines) {
                if let Some(line) = input.lines().get(i) {
                    context_after.push(line.clone());
                }
            }
            chunks.push(TranslateChunk {
                context_before,
                chunk,
                context_after,
            });
        }

        let chunks_len = chunks.len();

        let mut stream = stream::iter(chunks)
            .map(|chunk| self.translate_chunk(chunk, self.max_retry))
            .buffer_unordered(self.parallels);

        let mut progress = 1;

        while let Some(result) = stream.next().await {
            results.extend(result?);
            println!("Completed {}/{}", progress, chunks_len);
            progress += 1;
        }

        results.sort_by(|a, b| a.subtitle.index.cmp(&b.subtitle.index));
        let mut subtitles = Subtitles::new();
        for res in results {
            let line = res.subtitle.line;
            subtitles.add_line(line.start.clone(), line.end.clone(), line.text);
            subtitles.add_line(line.start, line.end, res.translated_text);
        }
        Ok(subtitles)
    }
}
