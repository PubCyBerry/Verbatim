//! 글과 지시를 언어 모델에 넘기고, 단계마다 걸린 시간과 답을 적는다.

use std::{
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    autotest::{Request, Rewrite},
    rewrite::{self, Order},
    settings::Change,
    writer::{Reply, Status},
};
use verbatim_engine::{asr::Abort, info};

use super::{GLANCE, go_on};
use crate::{controller::Controller, platform};

/// 모델을 열고 지시문을 읽을 때까지 기다리는 시간. 처음 열 때는 가중치를 저장하므로 오래 걸린다.
const PREPARE_WAIT: Duration = Duration::from_secs(120);

pub fn run(controller: &'static Controller, request: &Request, run: &Rewrite, stop: &Abort) -> Result<(), String> {
    controller.change(request.changes.iter().cloned());
    let model = controller.view.settings().writer;
    if let Some(think) = run.think {
        // 미리 읽는 지시문도 이 설정을 따른다.
        controller.change([Change::Thinks(model, think)]);
    }
    let writer = model.writer.ok_or("not a language model")?.kind;
    let think = controller.view.settings().thinks(model);
    let ask = rewrite::ask(Order {
        target: &run.text,
        said: &run.said,
        before: &[],
        dictionary: &[],
        writer,
        think,
        masks: false,
    })
    .map_err(|e| format!("cannot ask: {e:?}"))?;
    info!("Verbatim", "AUTOTEST_REWRITE_BEGIN model={} think={think} said={}", model.id, run.said);
    if run.prepare {
        let started = Instant::now();
        controller.prepare_writer();
        if !controller.view.wait_within(PREPARE_WAIT, |s| stop.is_set() || s.writer == Status::Ready) {
            return Err("the writer was not prepared".to_owned());
        }
        go_on(stop)?;
        info!("Verbatim", "AUTOTEST_REWRITE_PREPARED in {:.2}s", started.elapsed().as_secs_f64());
    }
    let (sender, replies) = mpsc::channel();
    let started = Instant::now();
    let id = controller.ask_writer(&ask, move |reply| {
        let _ = sender.send(reply);
    });
    if let Some(seconds) = run.stop_after_sec {
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(seconds));
            controller.stop_writer(id);
        });
    }
    loop {
        let reply = match replies.recv_timeout(GLANCE) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {
                go_on(stop).inspect_err(|_| controller.stop_writer(id))?;
                continue;
            }
        };
        let seconds = started.elapsed().as_secs_f64();
        match reply {
            Reply::Step(step) => info!("Verbatim", "AUTOTEST_REWRITE_STEP {step:?} at={seconds:.2}s"),
            Reply::Failed(failure) => return Err(format!("the writer failed: {failure:?}")),
            Reply::Done(done) => {
                let answer = if done.again { ask.answer_again(&done.text) } else { ask.answer(&done.text) };
                info!(
                    "Verbatim",
                    "AUTOTEST_REWRITE thinking={}ms total={}ms cut={} refused={:?} noted={:?} rss={}MB text={}",
                    done.thinking_ms,
                    done.total_ms,
                    done.cut,
                    answer.refused,
                    answer.noted,
                    platform::rss_bytes() >> 20,
                    answer.change.text.replace('\n', "\\n")
                );
            }
        }
    }
}
