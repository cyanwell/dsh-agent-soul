package dev.agentsoul.mobile.ui.chat

import org.junit.Assert.*
import org.junit.Test

class OneChatPolicyTest {
    private val first = TopicRef("s_1","a",1uL,"云南旅行")
    private val second = TopicRef("s_2","b",2uL,"云南会议")
    private val all = listOf(first,second)
    @Test fun overlappingNamesMustNotStealAConversation() {
        assertEquals(Destination.Resume(first),TopicRouting.route("继续云南旅行",all))
        assertEquals(Destination.Resume(second),TopicRouting.route("云南进度",all,second.key))
        assertTrue(TopicRouting.route("云南进度",all) is Destination.Choose)
        assertTrue(TopicRouting.route("云南旅行与云南会议",all) is Destination.Choose)
        assertTrue(TopicRouting.route("接着聊",all) is Destination.Choose)
        assertEquals(Destination.Create,TopicRouting.route("另一个事情",all))
        assertEquals(Destination.Create,TopicRouting.route("新话题 云南旅行",all))
        assertTrue(TopicRouting.route("继续",all,first.copy(created=2uL).key) is Destination.Choose)
    }
    @Test fun routingVerbsAreNotContentPolarity() {
        val delivery = TopicRef("s_3","b",3uL,"物流清单")
        val names = all + delivery
        for (text in listOf("不要再聊物流清单。","请勿把这段发到物流清单","物流清单这个话题先暂停。",
            "Do not send this to 物流清单", "Skip this. Don't discuss 物流清单")) {
            assertTrue(text, TopicRouting.route(text,names) is Destination.Choose)
        }
        assertEquals(Destination.Resume(delivery),TopicRouting.route("物流清单里不要改数量",names))
        assertEquals(Destination.Create,TopicRouting.route("请新建一个话题。物流清单",names))
        assertEquals(Destination.Create,TopicRouting.route("Open a new chat: 物流清单",names))
        assertEquals(Destination.Create,TopicRouting.route("换个话题。云南会议",names))
        assertEquals(Destination.Create,TopicRouting.route("另一个话题：云南会议",names))
        assertTrue(TopicRouting.route("我指的不是云南会议",names) is Destination.Choose)
        assertTrue(TopicRouting.route("不是“物流清单”",names) is Destination.Choose)
        assertEquals(Destination.Resume(first), TopicRouting.route("云南旅行，不要超过 200 元",names))
        assertEquals(Destination.Create,TopicRouting.route("另外一段对话，物流清单",names))
    }

    @Test fun tipsNeverReassignAUserMessage() {
        assertEquals(44,advisorCards.size)
        val card = localAdvisor("核对预设和主题对应关系").first()
        assertTrue(card.check.contains("预设"))
        assertTrue(localAdvisor("早上好呀").isEmpty())
        assertEquals(Destination.Resume(first),TopicRouting.route("云南旅行" + ADVICE_DELIMITER + "云南会议",all))
    }
    @Test fun renewedSessionAndNewActorHaveNoLease() {
        assertNotEquals(first.key,first.copy(created=99uL).key)
        assertNotEquals(first.key,first.copy(actor="another").key)
        val t=TopicLease(first.key,"t",1,100L)
        assertNull(t.next(second.key,"t",1,true,false,"step"))
        assertNull(t.next(first.key,"t",100,true,false,"step"))
        assertNull(t.next(first.key,"old",1,true,false,"step"))
        assertNull(t.next(first.key,"t",1,false,false,"step"))
        assertNull(t.next(first.key,"t",1,true,true,"step"))
        val next=t.next(first.key,"t",1,true,false,"step")!!
        assertNull(next.next(first.key,"t",2,true,false,"step"))
        val last=next.next(first.key,"t",2,true,false,"second")!!
        assertEquals(3,last.round)
        assertNull(last.next(first.key,"t",3,true,false,"third"))
    }
}
